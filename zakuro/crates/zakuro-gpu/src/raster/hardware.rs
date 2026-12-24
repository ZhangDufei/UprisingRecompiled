//! filling triangles on the host's GPU through Vulkan. the GPU runs the
//! title's vertex shader, clips and culls, then does what costs, the
//! pixels, texturing, lighting, the combiners, the tests and blending. a
//! draw with a geometry shader has the CPU work out its triangles the way
//! the software path does instead.
//!
//! guest memory stays where images live between command lists. a buffer a
//! list draws into goes up to the GPU the first time the list needs it,
//! unless it is still as the GPU left it, and comes back down only when
//! something else is about to read it, a texture, a fill or the CPU.
//!
//! a display transfer out of such a buffer runs on the GPU as well, then its
//! batch goes to the GPU without waiting for it, along with a copy of the
//! output for the host to read later. recording goes on in a second command
//! buffer meanwhile, so the CPU rarely waits for the GPU.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Cursor;
use std::sync::{mpsc, Arc, Condvar, Mutex, PoisonError};
use std::thread;

use ash::vk;

use super::slab::{SlabAllocation, SlabPool, SLAB_SIZE};
use super::{BoundTexture, DepthMap, DrawnTexture, Pass, Screen, Wrap, TEXTURE_UNIT_BASES};
use crate::blend::LogicOp;
use crate::fog;
use crate::pack::Material;
use crate::proctex;
use crate::{Picture, ScreenRef};
use crate::format::{morton_offset, ColorFormat};
use crate::lighting::{Lighting, Tables};
use crate::registers::*;
use crate::device::SharedDevice;
use crate::shader::glsl::{self, SEMANTICS};
use crate::shader::{Program, ShaderUnit, Vec4, DESCRIPTOR_SIZE, INPUT_REGISTERS, PROGRAM_SIZE};
use crate::GpuMemory;
use hasher::{QuickMap, QuickSet};

mod hasher;
mod post_fx_vk;

const SHADE_SPIRV: &[u8] = include_bytes!("../../shaders/shade.vert.spv");
const VERTEX_SPIRV: &[u8] = include_bytes!("../../shaders/raster.vert.spv");
const TESS_CTRL_SPIRV: &[u8] = include_bytes!("../../shaders/tess.tesc.spv");
const TESS_EVAL_SPIRV: &[u8] = include_bytes!("../../shaders/tess.tese.spv");
/// raster.vert built with PORTABLE_DEPTH, clamping clip Z in the vertex shader
/// for mobile/budget GPUs that lack hardware `depthClamp`.
const PORTABLE_VERTEX_SPIRV: &[u8] = include_bytes!("../../shaders/raster_portable.vert.spv");
const FRAGMENT_SPIRV: &[u8] = include_bytes!("../../shaders/raster.frag.spv");
/// raster.frag built with WRITES_DEPTH, for the draws whose depth the
/// rasterizer can't work out.
const FRAGMENT_DEPTH_SPIRV: &[u8] = include_bytes!("../../shaders/raster_depth.frag.spv");
const TRANSFER_SPIRV: &[u8] = include_bytes!("../../shaders/transfer.comp.spv");
const DEPTH_SPIRV: &[u8] = include_bytes!("../../shaders/depth.comp.spv");
const DEPTH_DOWNSCALE_SPIRV: &[u8] = include_bytes!("../../shaders/depth_downscale.comp.spv");
const UPRIGHT_SPIRV: &[u8] = include_bytes!("../../shaders/upright.comp.spv");
/// upright.comp built with TO_IMAGE, for a presenter sharing the device.
const UPRIGHT_IMAGE_SPIRV: &[u8] = include_bytes!("../../shaders/upright_image.comp.spv");

const COLOR_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;
const DEPTH_FORMAT: vk::Format = vk::Format::D24_UNORM_S8_UINT;
/// the depth format on GPUs that can't draw into DEPTH_FORMAT, AMD's, its
/// floats standing for the console's 24 bits, see float_depth.
const FLOAT_DEPTH_FORMAT: vk::Format = vk::Format::D32_SFLOAT_S8_UINT;

/// Initial and maximum size of each per-batch staging ring (vertices, uniforms, uploads).
/// Rings start at 8 MiB to save ~224 MiB of pinned host-visible VRAM at boot and lazily
/// double up to `RING_MAX` (64 MiB) whenever a batch needs more room.
const RING_INITIAL: u64 = 8 << 20;
const RING_MAX: u64 = 64 << 20;
/// Minimum headroom reserved past the ring flush threshold so one draw always fits.
const RING_MIN_HEADROOM: u64 = 5 << 20;
/// batches the GPU may be running while the next one is recorded, so the
/// emulation goes on meanwhile.
const IN_FLIGHT: usize = 3;

fn ring_usage() -> vk::BufferUsageFlags {
    vk::BufferUsageFlags::VERTEX_BUFFER
        | vk::BufferUsageFlags::INDEX_BUFFER
        | vk::BufferUsageFlags::UNIFORM_BUFFER
        | vk::BufferUsageFlags::STORAGE_BUFFER
        | vk::BufferUsageFlags::TRANSFER_SRC
}

/// a vertex is six vectors, position, color, texture coordinates 0 and 1,
/// coordinate 2 with the mapped depth, the quaternion and the view vector.
const VERTEX_SIZE: usize = 24 * 4;
/// the words of a draw's uniform block, the combiners, the texture units
/// and the flags, then the lighting.
/// the procedural texture's registers, at the end of the uniforms.
const PROCTEX_WORDS: usize = 8;
/// the fog's color, and room.
const FOG_WORDS: usize = 4;
/// live PBR + POM parameters, flags, and key light vector at the end of `Draw`.
const PBR_WORDS: usize = 12;
/// smooth Phong Tessellation projection matrix (4x vec4) + params (1x vec4) at the end of `Draw`.
const TESS_WORDS: usize = 20;
/// total graphics descriptor bindings (`0..=2` tex, `3` UBO, `4` tables, `5..=8` vertex, `9..=11` PBR maps).
const GRAPHICS_BINDINGS: usize = 12;
const UNIFORM_HEADER_WORDS: usize = 12 * 4 + 4 + 3 * 4 + 4;
const UNIFORM_LIGHTING_WORDS: usize = 328;
const UNIFORM_TAIL_START: usize = UNIFORM_HEADER_WORDS + UNIFORM_LIGHTING_WORDS;
const UNIFORM_WORDS: usize = UNIFORM_TAIL_START + PROCTEX_WORDS + FOG_WORDS + PBR_WORDS + TESS_WORDS;
const UNIFORM_SIZE: u64 = (UNIFORM_WORDS * 4) as u64;
/// 24 lighting tables of 256 entries, each a value and a step.
/// the lighting tables, then the procedural texture's, its noise, color
/// map and alpha map as values and steps and its colors and their steps as
/// two pairs each, then the fog's, a value and a step an entry.
const TABLES_SIZE: u64 = (24 * 256 + 3 * proctex::MAP_ENTRIES + 4 * proctex::COLOR_ENTRIES + fog::ENTRIES) as u64 * 8;
/// a shader program and its operand descriptors.
const PROGRAM_BYTES: u64 = ((PROGRAM_SIZE + DESCRIPTOR_SIZE) * 4) as u64;
/// the words of what a vertex shader reads besides its program, the float
/// uniforms, the integer ones, the bools and the entry point, the
/// semantics, the depth map, the viewport, and where each input register
/// finds its attribute and what it reads without one.
const SHADING_WORDS: usize = 96 * 4 + 4 * 4 + 4 + 24 + 4 + 4 + 16 * 4 + 16 * 4;
const SHADING_SIZE: u64 = (SHADING_WORDS * 4) as u64;
/// what a draw with a geometry shader adds after it: the geometry
/// program's float, integer and bool uniforms.
const GEOMETRY_WORDS: usize = 96 * 4 + 4 * 4 + 4;
const GEOMETRY_SHADING_SIZE: u64 = ((SHADING_WORDS + GEOMETRY_WORDS) * 4) as u64;
/// a draw with a geometry shader the GPU can't draw yet, which the CPU
/// draws meanwhile.
pub(super) const GEOMETRY_NOT_READY: &str = "the geometry draw's shader is not ready";
/// a semantic no output register carries, which takes its default.
pub(super) const MISSING: u32 = u32::MAX;
/// a semantic in an output attribute past the enabled registers, zero.
pub(super) const ZERO: u32 = u32::MAX - 1;

/// where each combiner stage's registers start.
const STAGE_REGISTERS: [usize; 6] = [0x0C0, 0x0C8, 0x0D0, 0x0D8, 0x0F0, 0x0F8];
const REG_UPDATE_BUFFER: usize = 0x0E0;
const REG_BUFFER_COLOR: usize = 0x0FD;
const REG_BLEND_COLOR: usize = 0x103;

/// the PICA's comparisons in its own order.
const COMPARES: [vk::CompareOp; 8] = [
    vk::CompareOp::NEVER,
    vk::CompareOp::ALWAYS,
    vk::CompareOp::EQUAL,
    vk::CompareOp::NOT_EQUAL,
    vk::CompareOp::LESS,
    vk::CompareOp::LESS_OR_EQUAL,
    vk::CompareOp::GREATER,
    vk::CompareOp::GREATER_OR_EQUAL,
];

/// what a draw needs from the rasterizer.
pub(super) struct Draw<'a> {
    pub(super) registers: &'a [u32],
    pub(super) target: u32,
    pub(super) format: ColorFormat,
    pub(super) width: u32,
    pub(super) height: u32,
    /// the pixels the draw may touch, left, bottom, right and top in window
    /// coordinates, y up.
    pub(super) scissor: [i32; 4],
    /// the depth and stencil buffer and its bytes per sample, when the draw
    /// uses one.
    pub(super) depth: Option<(u32, u32)>,
    pub(super) depth_map: DepthMap,
    pub(super) geometry: Geometry<'a>,
    pub(super) textures: &'a [Option<BoundTexture>; 3],
    pub(super) lighting: Option<&'a Lighting>,
    pub(super) tables: &'a Tables,
    /// whether the procedural texture is on, and its tables.
    pub(super) proctex: bool,
    pub(super) proctex_tables: &'a proctex::Tables,
    /// whether the fog is on, and its table.
    pub(super) fog: bool,
    pub(super) fog_table: &'a fog::Table,
}

/// size of each triple-buffered device-local replay staging buffer used for
/// arbitrary-t (> 60 FPS) frame interpolation (64 MiB per slot to accommodate
/// 2x Stereo 3D draw volume without overflowing).
const REPLAY_BUFFER_SIZE: u64 = 64 << 20;
const REPLAY_SLOTS: usize = 3;

/// where something is staged in the ring, and its bytes.
type Staged = (u64, u64);

/// Interpolation payload for a moving CPU-shaded (`Geometry::Placed`) draw in
/// arbitrary-`t` replay mode.
enum PlacedLerp {
    /// All vertices had `clip.w >= 1e-5` in both `before` and `now`, so `placed`
    /// is 1-to-1 with input vertices (`slots[i] == i`) and no CPU clipping ran.
    Direct {
        before: Vec<[f32; 24]>,
        now: Vec<[f32; 24]>,
        depth_map: DepthMap,
    },
    /// At least one vertex in `before` or `now` had `clip.w < 1e-5` (behind the
    /// camera, e.g. 3D floor/wall meshes on integrated GPUs). Interpolate in
    /// homogeneous clip space BEFORE CPU clipping and culling at `t`.
    Clipped {
        before: Vec<super::Vertex>,
        now: Vec<super::Vertex>,
        triangles: Vec<u32>,
        viewport: (f32, f32, f32, f32),
        size: (f32, f32),
        cull_mode: u32,
        depth_map: DepthMap,
        flip: u8,
    },
}

/// Metadata for a just-recorded moving `Geometry::Placed` draw awaiting its
/// `t = 0.0` (`Pass::ReplayPlacedBefore`) vertex capture.
#[derive(Clone, Copy)]
struct ReplayPlacedPending {
    slot_idx: usize,
    op_idx: usize,
    flip: u8,
    viewport: (f32, f32, f32, f32),
    size: (f32, f32),
    cull_mode: u32,
    depth_map: DepthMap,
}

/// one recorded twin operation in a 30 Hz frame tape, replayed on demand at any
/// interpolation fraction `t` in `0.0..=1.0` for high-refresh (> 60 FPS) output.
enum ReplayOp {
    /// initialize a surface's twin image before its first twin write in this frame.
    InitTwin {
        surface: usize,
        cleared_to: Option<vk::ClearValue>,
        /// index into `Surface::twin_init[slot_idx]` when restoring from a snapshot
        /// (`cleared_to.is_none()`), supporting multiple untwin/retwin passes per frame
        /// (e.g. Left & Right eyes reusing the same render target in Stereo 3D).
        init_index: Option<usize>,
    },
    /// clear rows of a twinned surface.
    ClearRows {
        surface: usize,
        rows: (u32, u32),
        pixel: [u8; 4],
        pixel_len: u8,
    },
    /// re-copy a texture out of a twinned source surface into `twin_copies`.
    CopyTexture {
        source: usize,
        row: u32,
        rows: u32,
        texture: DrawnTexture,
        copy_key: (DrawnTexture, u32),
        memory_image: Option<vk::Image>,
    },
    /// draw into twinned color/depth surfaces, optionally interpolating the vertex
    /// shader float uniforms at `t` from `base_shading` + `delta`, or lerping
    /// CPU-placed vertices (`placed_lerp`, e.g. 16:9 reticle/HUD or CPU-shaded 3D).
    Draw {
        recorded: Recorded,
        delta: Option<crate::interpolation::UniformDelta>,
        base_shading: Vec<u32>,
        placed_lerp: Option<PlacedLerp>,
    },
    /// transfer from source twin -> target twin and optionally rotate upright.
    DisplayTransfer {
        source: usize,
        target: usize,
        unscaled_constants: [i32; 11],
        copy_size: (u32, u32),
        output_tiled: bool,
        try_blit: bool,
        make_upright: bool,
    },
    /// run 3D-only Post-FX compute pipeline on twinned color+depth surfaces before 2D HUD.
    PostFx {
        color: usize,
        depth: usize,
        depth_map: DepthMap,
        reversed_depth: bool,
        shadow: Option<post_fx_vk::ShadowReplaySnapshot>,
    },
}

/// triple-buffered frame tape holding one 30 Hz frame's twin operations and
/// GPU-copied staging data for arbitrary-t replay.
#[derive(Default)]
struct ReplaySlot {
    buffer: Option<Local>,
    used: u64,
    batch_base: u64,
    batch_dirty: bool,
    ops: Vec<ReplayOp>,
    twinned: Vec<bool>,
    gen: Vec<u64>,
    /// number of `Surface::twin_init[slot_idx]` snapshots claimed per surface in this recording.
    twin_init_used: Vec<usize>,
    copied_gen: HashMap<(DrawnTexture, u32), (usize, u64)>,
    last_batch: Option<u64>,
    has_upright: bool,
    overflowed: bool,
}

impl ReplaySlot {
    fn twin_init_count(&self, idx: usize) -> usize {
        self.twin_init_used.get(idx).copied().unwrap_or(0)
    }

    fn record_twin_init(&mut self, idx: usize, next_count: usize) {
        if idx >= self.twin_init_used.len() {
            self.twin_init_used.resize(idx + 1, 0);
        }
        self.twin_init_used[idx] = next_count;
    }

    fn is_twinned(&self, idx: usize) -> bool {
        self.twinned.get(idx).copied().unwrap_or(false)
    }

    fn mark_twinned(&mut self, idx: usize) {
        if idx >= self.twinned.len() {
            self.twinned.resize(idx + 1, false);
        }
        self.twinned[idx] = true;
        self.bump_gen(idx);
    }

    fn untwin(&mut self, idx: usize) {
        if let Some(flag) = self.twinned.get_mut(idx) {
            *flag = false;
        }
    }

    fn bump_gen(&mut self, idx: usize) {
        if idx >= self.gen.len() {
            self.gen.resize(idx + 1, 0);
        }
        self.gen[idx] += 1;
    }

    fn surface_gen(&self, idx: usize) -> u64 {
        self.gen.get(idx).copied().unwrap_or(0)
    }

    fn reset_recording(&mut self) {
        self.used = 0;
        self.batch_base = 0;
        self.batch_dirty = false;
        self.ops.clear();
        self.twinned.clear();
        self.gen.clear();
        self.twin_init_used.clear();
        self.copied_gen.clear();
        self.has_upright = false;
        self.overflowed = false;
    }
}

/// a draw as recorded, once what it reads is staged, so the same draw can
/// go into the twins of its buffers later.
#[derive(Clone, Copy)]
struct Recorded {
    color: usize,
    depth: Option<usize>,
    pipeline: vk::Pipeline,
    viewport: vk::Viewport,
    scissor: vk::Rect2D,
    cull: vk::CullModeFlags,
    depth_test: bool,
    depth_compare: vk::CompareOp,
    depth_write: bool,
    stencil_test: bool,
    /// the stencil test register and the stencil op one.
    stencil: (u32, u32),
    writable: bool,
    blend_constants: [f32; 4],
    blend: Option<u32>,
    color_mask: u32,
    logic_op: Option<LogicOp>,
    views: [vk::ImageView; 3],
    samplers: [vk::Sampler; 3],
    pbr_views: [vk::ImageView; 3],
    pbr_sampler: vk::Sampler,
    uniforms: u64,
    tables: u64,
    /// where the program, its uniforms, the inputs and the indices are
    /// staged, for a draw the GPU shades.
    shaded: Option<[(u64, u64); 4]>,
    /// whether the bound pipeline runs a translated vertex shader (uses
    /// bindings 7 & 8 only, skipping bindings 5 & 6).
    translated_vertex: bool,
    /// where the vertices and the indices are, for one the CPU placed.
    placed: (u64, u64),
    count: u32,
}

/// what a graphics descriptor binding currently holds on `self.commands`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PushedBinding {
    Image(vk::ImageView, vk::Sampler),
    Buffer(vk::Buffer, u64, u64),
}

/// key for caching the last draw's `(color, depth)` target surface lookup.
#[derive(Clone, Copy, PartialEq, Eq)]
struct TargetKey {
    color_addr: u32,
    color_format: ColorFormat,
    width: u32,
    height: u32,
    depth: Option<(u32, u32)>,
}

/// what a draw sets besides its pipeline and what it reads, as bits to compare.
#[derive(Clone, Copy, PartialEq)]
struct DrawState {
    viewport: [u32; 6],
    scissor: [i32; 4],
    cull: u32,
    depth: (bool, i32, bool),
    stencil_test: bool,
    stencil: (u32, u32),
    writable: bool,
    blend_constants: [u32; 4],
    blend: Option<u32>,
    color_mask: u32,
    logic_op: Option<LogicOp>,
}

impl DrawState {
    fn of(r: &Recorded) -> DrawState {
        let v = &r.viewport;
        DrawState {
            viewport: [v.x.to_bits(), v.y.to_bits(), v.width.to_bits(), v.height.to_bits(), v.min_depth.to_bits(), v.max_depth.to_bits()],
            scissor: [r.scissor.offset.x, r.scissor.offset.y, r.scissor.extent.width as i32, r.scissor.extent.height as i32],
            cull: r.cull.as_raw(),
            depth: (r.depth_test, r.depth_compare.as_raw(), r.depth_write),
            stencil_test: r.stencil_test,
            stencil: r.stencil,
            writable: r.writable,
            blend_constants: r.blend_constants.map(f32::to_bits),
            blend: r.blend,
            color_mask: r.color_mask,
            logic_op: r.logic_op,
        }
    }
}

/// Pre-clip CPU-shaded vertex data for a `Geometry::Placed` draw, used by
/// arbitrary-`t` replay when any vertex crosses `clip.w < 1e-5`.
#[derive(Clone, Copy)]
pub(super) struct PlacedUnclipped<'a> {
    pub(super) shaded: &'a [super::Vertex],
    pub(super) order: Option<&'a [usize]>,
    pub(super) topology: u32,
    pub(super) all_inside: bool,
    pub(super) viewport: (f32, f32, f32, f32),
    pub(super) cull_mode: u32,
}

/// the triangles of a draw.
#[derive(Clone, Copy)]
pub(super) enum Geometry<'a> {
    /// shaded, clipped and culled on the CPU, placed vertices and the
    /// triangles, three indices each, that share them.
    Placed {
        vertices: &'a [Screen],
        indices: &'a [u32],
        unclipped: Option<PlacedUnclipped<'a>>,
    },
    /// for the GPU to shade.
    Shaded(&'a Shading<'a>),
}

/// vertices the GPU runs the vertex shader over.
pub(super) struct Shading<'a> {
    pub(super) unit: &'a ShaderUnit,
    pub(super) inputs: Inputs<'a>,
    /// three inputs a triangle.
    pub(super) indices: &'a [u32],
    /// where each varying is in the output registers.
    pub(super) semantics: [u32; 24],
    /// left, bottom, width and height.
    pub(super) viewport: (f32, f32, f32, f32),
    /// the face culling register.
    pub(super) cull: u32,
    /// the geometry shader after the vertex shader, the draw's vertices
    /// then its slots, as glsl::translate_geometry has them.
    pub(super) geometry: Option<GeometryShading<'a>>,
}

/// a draw's geometry shader and how the vertex shader feeds it.
#[derive(Clone, Copy)]
pub(super) struct GeometryShading<'a> {
    pub(super) unit: &'a ShaderUnit,
    pub(super) layout: glsl::GeometryLayout,
}

/// a draw's input registers, as the vertex shader gets them.
#[derive(Clone, Copy)]
pub(super) enum Inputs<'a> {
    /// each vertex's registers, worked out on the CPU.
    Decoded(&'a [[Vec4; INPUT_REGISTERS]]),
    /// the vertex arrays as guest memory holds them, the shader working
    /// out each vertex's registers itself.
    Raw(&'a RawInputs),
}

/// a draw's vertex arrays for the GPU to decode.
#[derive(Default)]
pub(super) struct RawInputs {
    /// each array's bytes from the first vertex the draw uses to the last,
    /// as an address and a length in one piece of host memory.
    pub(super) arrays: Vec<(u32, u32)>,
    /// for each input register, the attribute an array gives it.
    pub(super) fields: [Option<RawField>; INPUT_REGISTERS],
    /// what each register reads where no attribute gives a component.
    pub(super) defaults: [Vec4; INPUT_REGISTERS],
}

/// where an attribute is in its array, and what it is.
#[derive(Clone, Copy)]
pub(super) struct RawField {
    pub(super) array: usize,
    /// from one vertex to the next, and from a vertex's start, in bytes.
    pub(super) stride: u32,
    pub(super) offset: u32,
    /// signed byte, byte, signed short or float, and how many components.
    pub(super) ty: u32,
    pub(super) count: u32,
}

/// a block of words a draw stages, the uniforms or what else the vertex
/// shader reads, and the last one of its kind the batch holds.
#[derive(Default)]
struct Block {
    /// the words being gathered.
    words: Vec<u32>,
    /// the words staged last, and where, until the batch is handed over.
    last: Vec<u32>,
    at: Option<u64>,
}

impl Block {
    /// where the batch holds the words gathered, when they are the words
    /// the last block of the kind staged.
    fn staged(&self) -> Option<u64> {
        self.at.filter(|_| self.words == self.last)
    }

    /// the words gathered went into the batch at offset.
    fn staged_at(&mut self, offset: u64) {
        std::mem::swap(&mut self.words, &mut self.last);
        self.at = Some(offset);
    }
}

/// the fragment uniform block, keeping lighting words zeroed across
/// consecutive unlit draws so neither filling nor comparing touches the
/// 1,312-byte lighting region until a lit draw runs.
struct UniformBlock {
    words: Vec<u32>,
    last: Vec<u32>,
    words_lit_zeroed: bool,
    last_lit_zeroed: bool,
    at: Option<u64>,
}

impl UniformBlock {
    fn new() -> Self {
        Self {
            words: vec![0; UNIFORM_WORDS],
            last: vec![0; UNIFORM_WORDS],
            words_lit_zeroed: true,
            last_lit_zeroed: true,
            at: None,
        }
    }

    fn staged(&self) -> Option<u64> {
        self.at.filter(|_| {
            if self.words_lit_zeroed && self.last_lit_zeroed {
                self.words[..UNIFORM_HEADER_WORDS] == self.last[..UNIFORM_HEADER_WORDS]
                    && self.words[UNIFORM_TAIL_START..] == self.last[UNIFORM_TAIL_START..]
            } else {
                self.words == self.last
            }
        })
    }

    fn staged_at(&mut self, offset: u64) {
        std::mem::swap(&mut self.words, &mut self.last);
        std::mem::swap(&mut self.words_lit_zeroed, &mut self.last_lit_zeroed);
        self.at = Some(offset);
    }
}

fn vk_error(what: &'static str) -> impl Fn(vk::Result) -> String {
    move |error| format!("could not {what}, {error}")
}

struct Buffer {
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    size: u64,
    mapped: *mut u8,
    /// the host's view needs invalidating before it reads what the GPU wrote.
    incoherent: bool,
}

struct Image {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    /// Separate single-aspect `(depth, stencil)` views for GPU compute depth downscaling
    /// on drivers that omit `VK_FORMAT_FEATURE_BLIT_DST_BIT` on depth formats.
    depth_views: Option<(vk::ImageView, vk::ImageView)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Color(ColorFormat),
    /// bytes per sample, 2 for D16, 3 for D24 and 4 for D24S8.
    Depth(u32),
}

impl Kind {
    fn bytes(self) -> u32 {
        match self {
            Kind::Color(format) => format.bytes_per_pixel() as u32,
            Kind::Depth(bytes) => bytes,
        }
    }
}

/// a color or depth buffer of the guest's, kept on the GPU with its rows
/// bottom first, the other way from memory, see draw.
struct Surface {
    image: Image,
    addr: u32,
    width: u32,
    height: u32,
    scale: u32,
    twin_scale: u32,
    kind: Kind,
    /// tiled the way the PICA draws, or in plain rows, as a display
    /// transfer can leave its output.
    tiled: bool,
    /// the guest's bytes the last time the image matched them.
    shadow: Vec<u8>,
    /// the pixel all of those are, when a fill left them so or memory held
    /// nothing else, standing in for them. a frame's fills would copy
    /// megabytes into shadows, and memory compares faster with a pixel.
    pixel: Option<[u8; 4]>,
    /// the image is known to match guest memory in this batch.
    checked: bool,
    /// the rows drawn into since guest memory last got the image, rows of
    /// memory from the buffer's start, whole rows of tiles.
    dirty: Option<(u32, u32)>,
    /// the rows of those whose reads the CPU was told to ask for first.
    guarded: Option<(u32, u32)>,
    /// and those its writes have to wait for, see guard_writes.
    write_guarded: Option<(u32, u32)>,
    /// rows a fill cleared while others it drew had not come down, which
    /// another surface over the same memory may have drawn over since.
    cleared: Option<(u32, u32)>,
    /// bytes a fill wrote after the GPU drew there, from the buffer's start,
    /// memory's from then on and none of the image's, what it drew past
    /// them still has to come down, around them.
    stale: Option<(u32, u32)>,
    capture: Option<Capture>,
    /// when drawing scaled, an image at the console's resolution the
    /// surface goes through on its way to and from guest memory, and a
    /// copy of the scaled image for showing it.
    native: Option<Image>,
    screen: Option<Capture>,
    /// the picture screen would copy out, kept on the GPU instead when the
    /// presenter shares the device.
    upright: Option<Upright>,
    /// counts the changes to the image, for the textures copied from it.
    generation: u64,
    /// the buffer as frame interpolation's picture in between has it, kept
    /// made for the next time once it no longer differs.
    twin: Option<Image>,
    /// the twin holds the buffer in between, which differs from the image.
    twinned: bool,
    /// counts the changes to the twin, as generation does the image's.
    twin_generation: u64,
    /// what the whole image was last cleared to, at that generation: while
    /// generation is still that, the image is nothing but the clear, and a
    /// twin made of it is cleared the same rather than copied
    cleared_to: Option<(u64, vk::ClearValue)>,
    /// the twin turned upright, as upright has the image.
    twin_upright: Option<Upright>,
    /// initial surface snapshots per replay slot when a twinned surface was not
    /// freshly cleared before its first draw in arbitrary-t replay mode (multiple
    /// snapshots per slot allow Stereo 3D eyes reusing one render target).
    twin_init: [Vec<Image>; REPLAY_SLOTS],
    /// `Hardware::checked_epoch` at which `overdrawn` last invalidated
    /// overlapping surfaces over `overdrawn_rows` (excluding `overdrawn_pair`).
    overdrawn_epoch: u64,
    overdrawn_rows: Option<(u32, u32)>,
    overdrawn_pair: Option<usize>,
    /// Number of 3D depth-using draws accumulated on this top-screen color surface since clear/transfer.
    depth_3d_draws: u32,
    /// Most recent depth surface paired with this color surface `(depth_idx, depth_map, reversed_depth)`.
    paired_depth: Option<(usize, DepthMap, bool)>,
    /// Clear depth value last written to this depth surface (default `1.0`).
    depth_clear_value: f32,
    /// Whether 3D Post-FX has already run on this surface for the current frame.
    post_fx_applied: bool,
}

impl Surface {
    fn size(&self) -> u32 {
        self.width * self.height * self.kind.bytes()
    }

    fn overlaps(&self, addr: u32, len: u32) -> bool {
        addr < self.addr + self.size() && self.addr < addr + len
    }

    /// the bytes a row of the buffer takes.
    fn row_bytes(&self) -> u32 {
        self.width * self.kind.bytes()
    }

    /// whether the shadow holds bytes over a range of the buffer's memory,
    /// one starting at a pixel. the shadow holds all of the buffer or none.
    fn shadows(&self, range: std::ops::Range<usize>, bytes: &[u8]) -> bool {
        match self.pixel {
            Some(pixel) => {
                debug_assert!(range.start.is_multiple_of(self.kind.bytes() as usize));
                range.end <= self.size() as usize
                    && bytes.len() == range.len()
                    && crate::pattern::holds(bytes, &pixel[..self.kind.bytes() as usize])
            }
            None => self.shadow.get(range) == Some(bytes),
        }
    }

    /// has the shadow hold the buffer's bytes as memory does, through the
    /// pixel they all are when they are, as memory under a buffer the GPU
    /// draws often is.
    fn keep(&mut self, bytes: &[u8]) {
        let bpp = self.kind.bytes() as usize;
        let size = self.size() as usize;
        match bytes.get(..bpp).filter(|pixel| bytes.len() == size && crate::pattern::holds(bytes, pixel)) {
            Some(pixel) => self.keep_pixel(pixel),
            None => {
                // copied, so each shadow keeps a size of its own
                self.pixel = None;
                self.shadow.clear();
                self.shadow.extend_from_slice(bytes);
            }
        }
    }

    /// has the shadow hold the pixel all over the buffer.
    fn keep_pixel(&mut self, pixel: &[u8]) {
        let mut kept = [0; 4];
        kept[..pixel.len()].copy_from_slice(pixel);
        self.pixel = Some(kept);
    }

    /// has the shadow hold the pixel over a range of the buffer's memory,
    /// one starting at a pixel, when it holds the buffer at all.
    fn keep_rows(&mut self, range: std::ops::Range<usize>, pixel: &[u8]) {
        // a shadow all of the same pixel holds them already
        if self.pixel.is_none_or(|kept| kept[..pixel.len()] != *pixel) {
            if let Some(shadow) = self.shadow().get_mut(range) {
                crate::pattern::fill(shadow, pixel);
            }
        }
    }

    /// the shadow's bytes, written out where a pixel stood in for them.
    fn shadow(&mut self) -> &mut Vec<u8> {
        if let Some(pixel) = self.pixel.take() {
            self.shadow.resize(self.size() as usize, 0);
            crate::pattern::fill(&mut self.shadow, &pixel[..self.kind.bytes() as usize]);
        }
        &mut self.shadow
    }

    /// whether guest memory over a range is behind the image, where the GPU
    /// drew. titles pack buffers tightly, one's unused rows can be
    /// another's, and only rows really drawn matter.
    fn dirty_overlaps(&self, addr: u32, len: u32) -> bool {
        self.dirty.is_some_and(|(start, end)| {
            let (from, to) = (self.addr + start * self.row_bytes(), self.addr + end * self.row_bytes());
            let overlaps = |from: u32, to: u32| from < to && addr < to && from < addr + len;
            match self.stale {
                // what a fill wrote over since is memory's
                Some((stale_from, stale_to)) => {
                    overlaps(from, to.min(self.addr + stale_from)) || overlaps(from.max(self.addr + stale_to), to)
                }
                None => overlaps(from, to),
            }
        })
    }

    /// a fill wrote over some of the bytes it drew, which are memory's now,
    /// the rest of what it drew stays on the GPU until something needs it.
    /// false when they do not join the bytes stale already, one span holds
    /// them all.
    fn supersede(&mut self, addr: u32, len: u32) -> bool {
        let start = addr.max(self.addr) - self.addr;
        let end = ((addr as u64 + len as u64).min(self.addr as u64 + self.size() as u64) - self.addr as u64) as u32;
        let joined = match self.stale {
            None => Some((start, end)),
            Some((from, to)) if start <= to && from <= end => Some((from.min(start), to.max(end))),
            Some(_) => None,
        };
        if let Some(span) = joined {
            self.stale = Some(span);
            // memory is newer than the image there, a draw looks again
            self.checked = false;
        }
        joined.is_some()
    }

    /// the GPU changed rows of the image, rows of memory from the start.
    fn drew(&mut self, (start, end): (u32, u32)) {
        let rows = ((start / 8 * 8).min(self.height), end.div_ceil(8).saturating_mul(8).min(self.height));
        self.dirty = Some(match self.dirty {
            Some((from, to)) => (from.min(rows.0), to.max(rows.1)),
            None => rows,
        });
        self.replaced();
    }

    /// the GPU changed the whole image.
    fn changed(&mut self) {
        self.drew((0, self.height));
    }

    /// has the CPU's reads of the rows drawn ask for them first, until
    /// guest memory gets them. draw does it for depth buffers alone.
    fn guard<M: GpuMemory>(&mut self, memory: &mut M) {
        let row = self.row_bytes();
        if let Some((addr, len)) = widen(&mut self.guarded, self.dirty, self.addr, row) {
            memory.guard(addr, len);
        }
    }

    /// has the rows drawn reach guest memory before the CPU writes over
    /// them, as on the console, where the GPU put its pixels there at once.
    /// a title can put something else where a buffer it is done with was,
    /// which the drawing written back later would break.
    fn guard_writes<M: GpuMemory>(&mut self, _memory: &mut M) {
        #[cfg(not(target_os = "horizon"))]
        {
            let row = self.row_bytes();
            if let Some((addr, len)) = widen(&mut self.write_guarded, self.dirty, self.addr, row) {
                _memory.guard_writes(addr, len);
            }
        }
    }

    /// the image holds something new, the copies of it are old.
    fn replaced(&mut self) {
        self.generation += 1;
        for capture in [&mut self.capture, &mut self.screen].into_iter().flatten() {
            capture.current = false;
        }
        if let Some(upright) = &mut self.upright {
            upright.current = false;
        }
    }

    /// what a capture holds, when it still has the image.
    fn captured(&self) -> Option<&Capture> {
        self.capture.as_ref().filter(|capture| self.dirty.is_some() && capture.current)
    }

    /// the buffer is the same in between as it is, all of it was cleared
    /// or memory gave it.
    fn untwin(&mut self) {
        self.twinned = false;
    }

    /// something was drawn into the twin.
    fn twin_changed(&mut self) {
        self.twin_generation += 1;
    }
}

/// ZAKURO_TRANSFER_BLIT=0: every display transfer and texture copy on the
/// transfer shader, none as a blit.
static TRANSFER_BLIT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

fn transfer_blit() -> bool {
    std::env::var("ZAKURO_TRANSFER_BLIT").map_or(true, |v| v != "0")
}

/// ZAKURO_HW_WBUFFER=0 keeps w-buffer draws writing gl_FragDepth in the
/// fragment shader instead of letting hardware z/w depth (with Early-Z) do
/// the test while fog still uses linear w-depth.
fn hw_wbuffer() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if cfg!(test) {
        return false;
    }
    *ON.get_or_init(|| std::env::var("ZAKURO_HW_WBUFFER").map_or(true, |v| v != "0"))
}

/// ZAKURO_TWIN_BLOOM=1 twins small offscreen glow/bloom targets (<= 128x256)
/// on Pass::Real draws too, instead of reusing Real's blurred glow in Twin.
fn twin_bloom() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if cfg!(test) {
        return true;
    }
    *ON.get_or_init(|| std::env::var("ZAKURO_TWIN_BLOOM").is_ok_and(|v| v != "0"))
}

/// ZAKURO_1X_BLOOM=0 scales small offscreen tiled targets (<= 128x256) up by
/// the rendering resolution instead of keeping them at 1x native scale.
fn one_x_bloom() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if cfg!(test) {
        return false;
    }
    *ON.get_or_init(|| std::env::var("ZAKURO_1X_BLOOM").map_or(true, |v| v != "0"))
}

/// ZAKURO_TWIN_SCALE controls the resolution scale of interpolated in-between
/// ("twin") surfaces relative to their real surface's scale:
/// - unset or "auto" (default): `(scale - 1).max(1)` (3x -> 2x, 2x -> 1x)
/// - "0" or "same": `scale` (renders twins at full real scale)
/// - "1".."8": explicit cap `n.clamp(1, scale)`
fn configured_twin_scale(scale: u32, mixed: bool) -> u32 {
    if scale <= 1 {
        return 1;
    }
    #[cfg(test)]
    {
        return if mixed { (scale - 1).max(1) } else { scale };
    }
    #[cfg(not(test))]
    {
        let _ = mixed;
        #[derive(Clone, Copy)]
        enum Mode {
            Auto,
            Same,
            Fixed(u32),
        }
        static MODE: std::sync::OnceLock<Mode> = std::sync::OnceLock::new();
        let mode = *MODE.get_or_init(|| match std::env::var("ZAKURO_TWIN_SCALE").ok().as_deref().map(str::trim) {
            None | Some("") | Some("auto") => Mode::Auto,
            Some("0") | Some("same") => Mode::Same,
            Some(other) => match other.parse::<u32>() {
                Ok(0) => Mode::Same,
                Ok(n) => Mode::Fixed(n.clamp(1, crate::MAX_SCALE)),
                Err(_) => Mode::Auto,
            },
        });
        match mode {
            Mode::Auto => {
                if cfg!(target_os = "horizon") {
                    (scale - 1).max(1)
                } else {
                    scale
                }
            }
            Mode::Same => scale,
            Mode::Fixed(n) => n.min(scale).max(1),
        }
    }
}

/// the format, the uses and the aspects of the image a surface of a kind
/// draws into, depth buffers in the depth format given.
fn surface_image(kind: Kind, depth_format: vk::Format, depth_samples: bool) -> (vk::Format, vk::ImageUsageFlags, vk::ImageAspectFlags) {
    let (format, usage, aspect) = match kind {
        Kind::Color(_) => (
            COLOR_FORMAT,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
        ),
        Kind::Depth(_) => (
            depth_format,
            if depth_samples {
                vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::SAMPLED
            } else {
                vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT
            },
            vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL,
        ),
    };
    (format, usage | vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST, aspect)
}

/// how big a game's pipelines get before they are thrown away and compiled
/// again, a session of Ocarina of Time 3D makes 1.3 MB of them, Kid Icarus
/// on NVK about 80 KB a pipeline, 78 MB after a dozen chapters: thrown away,
/// the next run compiles every one again, a cold start for minutes.
const MOST_PIPELINE_BYTES: u64 = 512 << 20;

/// where the pipelines compiled for a game are kept, the system's place for
/// caches. each game keeps its own, all of them in one file only grew, the
/// pipelines of every game played and of every version of Zakuro, to
/// hundreds of megabytes read into memory at every start. the tests keep
/// none, theirs are no use to anyone playing.
pub(crate) fn pipeline_cache(title: u64) -> Option<std::path::PathBuf> {
    if cfg!(test) {
        return None;
    }
    if cfg!(target_os = "horizon") {
        // ZAKURO_COLD_PIPELINES: a cache of its own, emptied at start, so
        // every scene is new to the driver (measuring) and the kept one
        // stays as it was
        if std::env::var_os("ZAKURO_COLD_PIPELINES").is_some() {
            static EMPTIED: std::sync::Once = std::sync::Once::new();
            let dir = "sdmc:/switch/uprisingnx/data/cache/cold";
            EMPTIED.call_once(|| {
                let _ = std::fs::remove_dir_all(dir);
                log::info!(target: "zakuro_gpu::pipelines", "pipelines from cold: {dir} emptied");
            });
            return Some(std::path::PathBuf::from(format!("{dir}/{title:016X}.bin")));
        }
        return Some(std::path::PathBuf::from(format!("sdmc:/switch/uprisingnx/data/cache/pipelines/{title:016X}.bin")));
    }
    if let Some(override_dir) = crate::pipeline_cache_dir_override() {
        return Some(override_dir.join(format!("{title:016X}.bin")));
    }
    let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(std::path::PathBuf::from);
    let dir = if cfg!(windows) {
        var("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|home| home.join("Library/Caches"))
    } else {
        var("XDG_CACHE_HOME").or_else(|| var("HOME").map(|home| home.join(".cache")))
    }?;
    let dir = dir.join("zakuro");
    // the one file every game shared before
    let old = dir.join("pipelines.bin");
    if old.exists() {
        match std::fs::remove_file(&old) {
            Ok(()) => log::info!("removed {}, each game keeps its own pipelines now", old.display()),
            Err(error) => log::warn!("could not remove {}, {error}", old.display()),
        }
    }
    Some(dir.join("pipelines").join(format!("{title:016X}.bin")))
}

/// magic header identifying an LZ4-compressed pipeline cache file.
const PIPELINE_CACHE_LZ4_MAGIC: &[u8; 8] = b"ZKRPLZ4\0";

/// the pipelines kept for a game, none when there are none or they grew past
/// MOST_PIPELINE_BYTES, which then go. Returns `(bytes, needs_migration)` where
/// `needs_migration` is true if the on-disk file was uncompressed legacy format.
fn read_pipeline_cache(path: &std::path::Path) -> Option<(Vec<u8>, bool)> {
    let started = std::time::Instant::now();
    let size = std::fs::metadata(path).ok()?.len();
    if size > MOST_PIPELINE_BYTES {
        log::info!("the {} MB of pipelines in {} are compiled again", size >> 20, path.display());
        let _ = std::fs::remove_file(path);
        return None;
    }
    let raw = std::fs::read(path).ok()?;
    if let Some(payload) = raw.strip_prefix(PIPELINE_CACHE_LZ4_MAGIC) {
        match lz4_flex::decompress_size_prepended(payload) {
            Ok(data) => {
                if data.len() as u64 > MOST_PIPELINE_BYTES {
                    log::info!("the {} MB of pipelines in {} are compiled again", data.len() >> 20, path.display());
                    let _ = std::fs::remove_file(path);
                    return None;
                }
                log::info!(
                    "pipelines: read {} KB ({} KB raw) in {:.0} ms",
                    raw.len() / 1024,
                    data.len() / 1024,
                    started.elapsed().as_secs_f64() * 1000.0,
                );
                Some((data, false))
            }
            Err(error) => {
                log::warn!("corrupt compressed pipeline cache {}, {error}", path.display());
                let _ = std::fs::remove_file(path);
                None
            }
        }
    } else {
        log::info!(
            "pipelines: read {} KB uncompressed in {:.0} ms (will compress on save)",
            raw.len() / 1024,
            started.elapsed().as_secs_f64() * 1000.0,
        );
        Some((raw, true))
    }
}

/// keeps the pipelines compiled so far for the next run, by way of a file
/// of its own, so a run killed halfway leaves the last one whole.
fn save_pipeline_cache(device: &ash::Device, cache: vk::PipelineCache, path: &std::path::Path) {
    let started = std::time::Instant::now();
    // SAFETY: the cache is the device's, and taking its data needs no one
    // else to keep off it
    let data = match unsafe { device.get_pipeline_cache_data(cache) } {
        Ok(data) => data,
        Err(error) => {
            log::warn!("could not read the pipeline cache, {error}");
            return;
        }
    };
    let raw_size = data.len();
    let compressed = lz4_flex::compress_prepend_size(&data);
    drop(data);
    let disk_size = PIPELINE_CACHE_LZ4_MAGIC.len() + compressed.len();
    let partial = path.with_extension(format!("{}.partial", std::process::id()));
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| {
            use std::io::Write;
            let mut file = std::fs::File::create(&partial)?;
            file.write_all(PIPELINE_CACHE_LZ4_MAGIC)?;
            file.write_all(&compressed)?;
            Ok(())
        })
        .and_then(|()| {
            if cfg!(target_os = "horizon") {
                let _ = std::fs::remove_file(path);
            }
            std::fs::rename(&partial, path)
        });
    match written {
        Ok(()) => log::info!(
            "pipelines: saved {} KB ({} KB raw) to {} in {:.0} ms",
            disk_size / 1024,
            raw_size / 1024,
            path.display(),
            started.elapsed().as_secs_f64() * 1000.0,
        ),
        Err(error) => {
            log::warn!("could not save the pipeline cache to {}, {error}", path.display());
            let _ = std::fs::remove_file(&partial);
        }
    }
}

/// how long the compiler thread waits between keeping what it compiled, a
/// run that does not end well losing no more than that.
const SAVE_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

/// how much a surface holds the latest of some of its rows of memory, of
/// those over the same rows, what the GPU drew there and guest memory lacks
/// first, then the taller, which titles draw a shorter buffer into the start
/// of. drawn in other rows, it may have older ones there.
fn newest(surface: &Surface, (start, end): (u32, u32)) -> (bool, u32) {
    (surface.dirty.is_some_and(|(from, to)| from < end && start < to), surface.height)
}

/// the rows of memory of a tiled surface a fill covers, when it covers some
/// of its rows of tiles whole but not all of them.
fn rows_filled(surface: &Surface, addr: u32, len: u32) -> Option<(u32, u32)> {
    let row = surface.row_bytes() as u64;
    let start = (addr as u64).max(surface.addr as u64) - surface.addr as u64;
    let end = (addr as u64 + len as u64).min(surface.addr as u64 + surface.size() as u64);
    let end = end.checked_sub(surface.addr as u64)?;
    let whole = |offset: u64| offset.is_multiple_of(row * 8);
    let partial = start > 0 || end < surface.size() as u64;
    (surface.tiled && end > start && partial && whole(start) && whole(end)).then(|| ((start / row) as u32, (end / row) as u32))
}

/// the rows of a span left once other rows are taken out of it, which can
/// only shorten it at either end, rows in its middle leave all of it.
fn without((start, end): (u32, u32), (from, to): (u32, u32)) -> Option<(u32, u32)> {
    if from <= start && end <= to {
        None
    } else if from <= start && start < to {
        Some((to, end))
    } else if from < end && end <= to {
        Some((start, from))
    } else {
        Some((start, end))
    }
}

/// where a pixel's bytes are in a buffer of guest memory, from its start.
fn pixel_offset(tiled: bool, x: u32, y: u32, width: u32, bpp: u32) -> usize {
    if tiled {
        morton_offset(x, y, width, bpp) as usize
    } else {
        ((y * width + x) * bpp) as usize
    }
}

/// a screen's newest picture turned upright into an image that a presenter
/// sharing the device draws straight from, and the batch that drew it. one
/// is enough, every batch starts with a barrier that waits for the presents
/// submitted before it, so no picture is drawn over while one shows it.
struct Upright {
    image: Image,
    batch: u64,
    /// monotonic `Hardware::replay_gen` when produced by `replay_between_ops` (0 otherwise).
    replay_gen: u64,
    /// nothing changed the surface since.
    current: bool,
}

/// a copy of a surface on its way to the host, recorded along with what
/// changed the surface so reading it back needs no batch of its own.
struct Capture {
    buffer: Buffer,
    /// the batch that fills it.
    batch: u64,
    /// nothing changed the surface since.
    current: bool,
    /// a screen shows the surface, so each picture is read out of the
    /// buffer as its batch finishes, before a later one fills it again.
    watched: bool,
    /// the last pictures read out, and the batches that drew them.
    pictures: VecDeque<(u64, Arc<Vec<u8>>)>,
}

/// kinds of work the GPU does, to tell where its time goes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Work {
    Other,
    Draw,
    Upload,
    Clear,
    Transfer,
    Capture,
    Copy,
    Download,
    Barrier,
    /// filling a surface's twin before a draw in between goes into it
    Twin,
    /// a depth buffer read as a texture, copied out and converted
    Depth,
    /// a color texture copied out of a surface drawn into, as a blit
    Snapshot,
}

/// a blend function's bits as the pipeline keeps them (equations add,
/// color and alpha one of the source and zero of the destination): the
/// fragment as it is, the same as no blending
const BLEND_COPY: u32 = 0x0101_0000;

const WORK_NAMES: [&str; 12] = ["other", "draw", "upload", "clear", "transfer", "capture", "copy", "download", "barrier", "twin", "depth", "snapshot"];

/// what the pipeline statistics count, in the order the results come.
const STATISTICS: vk::QueryPipelineStatisticFlags = vk::QueryPipelineStatisticFlags::from_raw(
    vk::QueryPipelineStatisticFlags::VERTEX_SHADER_INVOCATIONS.as_raw()
        | vk::QueryPipelineStatisticFlags::CLIPPING_PRIMITIVES.as_raw()
        | vk::QueryPipelineStatisticFlags::FRAGMENT_SHADER_INVOCATIONS.as_raw()
        | vk::QueryPipelineStatisticFlags::COMPUTE_SHADER_INVOCATIONS.as_raw(),
);
/// timestamps a batch can take.
const TIMESTAMPS: u32 = 4096;
/// batches the times are added up over before they are logged.
const TIMED_BATCHES: u32 = 30;

/// the GPU's time per kind of work, from timestamps written whenever the
/// work changes kind, ZAKURO_GPU_TIMES=1 turns it on.
struct Timing {
    /// nanoseconds a tick of the GPU's clock lasts.
    period: f64,
    /// each command buffer's timestamps, and the work between them.
    pools: HashMap<vk::CommandBuffer, (vk::QueryPool, Vec<(Work, u32)>)>,
    current: Work,
    /// ZAKURO_GPU_DRAW_TIMES=1: a stamp after every draw, and the kind of
    /// draw the work since the last stamp was (see Hardware::draw_class),
    /// with the milliseconds and draws of each kind
    per_draw: bool,
    current_class: u32,
    by_class: HashMap<u32, (f64, u32)>,
    /// with per_draw, each command buffer's pool of fragment counts, one
    /// query a draw, and the kind of each draw counted; the fragments of
    /// each kind
    draw_counts: HashMap<vk::CommandBuffer, (vk::QueryPool, Vec<u32>)>,
    class_fragments: HashMap<u32, u64>,
    /// milliseconds per kind of work.
    totals: [f64; WORK_NAMES.len()],
    batches: u32,
    barriers: u64,
    renderings: u64,
    draws: u64,
    /// each command buffer's pipeline statistics, when the device keeps
    /// them, and the vertices, primitives past clipping, fragments and
    /// compute invocations they added up to.
    statistics: Option<HashMap<vk::CommandBuffer, vk::QueryPool>>,
    counts: [u64; 4],
    /// milliseconds the host waited for the GPU and how many times, for a
    /// batch to record the next in, then for what it needed done.
    waited: [(f64, u32); 2],
    /// GPU ticks: the last batch's end, the first logged batch's start;
    /// milliseconds between batches, the longest.
    last_end: u64,
    span_start: u64,
    gaps: f64,
    longest_gap: f64,
}

/// where renderings were ended, by the line that ended them, for
/// ZAKURO_GPU_TIMES.
static RENDER_ENDS: std::sync::Mutex<std::collections::BTreeMap<u32, u32>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// what the host waited for the GPU for.
#[derive(Clone, Copy)]
enum Wait {
    /// a batch to record in, all of them in flight.
    Room,
    /// work done, to read what it wrote or reuse what it read.
    Done,
}

/// a batch's command buffer, the fence the GPU signals once done with it and
/// the ring it stages in.
struct Frame {
    commands: vk::CommandBuffer,
    fence: vk::Fence,
    ring: Buffer,
    /// the batch it holds while the GPU may still be running it.
    pending: Option<u64>,
    /// descriptor pools used by this batch when `VK_KHR_push_descriptor` is absent.
    descriptor_pools: Vec<vk::DescriptorPool>,
}

#[derive(Default)]
struct PoolAllocator {
    current: Vec<vk::DescriptorPool>,
    spare: Vec<vk::DescriptorPool>,
}

impl PoolAllocator {
    fn create_pool(device: &ash::Device) -> Result<vk::DescriptorPool, String> {
        const MAX_SETS: u32 = 1024;
        let sizes = [
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
                descriptor_count: MAX_SETS * 6,
            },
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::UNIFORM_BUFFER,
                descriptor_count: MAX_SETS * 2,
            },
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::STORAGE_BUFFER,
                descriptor_count: MAX_SETS * 4,
            },
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::STORAGE_IMAGE,
                descriptor_count: MAX_SETS * 2,
            },
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::SAMPLED_IMAGE,
                descriptor_count: MAX_SETS * 6,
            },
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::SAMPLER,
                descriptor_count: MAX_SETS * 2,
            },
        ];
        let info = vk::DescriptorPoolCreateInfo::default()
            .max_sets(MAX_SETS)
            .pool_sizes(&sizes);
        // SAFETY: `device` is valid and `info` lives for the duration of this call.
        unsafe { device.create_descriptor_pool(&info, None) }
            .map_err(vk_error("create a descriptor pool"))
    }

    fn ensure_current_pool(&mut self, device: &ash::Device) -> Result<(), String> {
        if self.current.is_empty() {
            let pool = match self.spare.pop() {
                Some(pool) => pool,
                None => Self::create_pool(device)?,
            };
            self.current.push(pool);
        }
        Ok(())
    }

    unsafe fn allocate_and_bind(
        &mut self,
        device: &ash::Device,
        commands: vk::CommandBuffer,
        bind_point: vk::PipelineBindPoint,
        pipeline_layout: vk::PipelineLayout,
        set_layout: vk::DescriptorSetLayout,
        writes: &[vk::WriteDescriptorSet<'_>],
    ) -> Result<(), String> {
        let layouts = [set_layout];
        let mut allocated = None;
        if let Some(&pool) = self.current.last() {
            let info = vk::DescriptorSetAllocateInfo::default()
                .descriptor_pool(pool)
                .set_layouts(&layouts);
            match device.allocate_descriptor_sets(&info) {
                Ok(sets) => allocated = Some(sets[0]),
                Err(vk::Result::ERROR_OUT_OF_POOL_MEMORY | vk::Result::ERROR_FRAGMENTED_POOL) => {}
                Err(error) => return Err(vk_error("allocate a descriptor set")(error)),
            }
        }
        let set = match allocated {
            Some(set) => set,
            None => {
                let pool = match self.spare.pop() {
                    Some(pool) => pool,
                    None => Self::create_pool(device)?,
                };
                self.current.push(pool);
                let info = vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(pool)
                    .set_layouts(&layouts);
                device
                    .allocate_descriptor_sets(&info)
                    .map_err(vk_error("allocate a descriptor set"))?[0]
            }
        };
        let mut updated: Vec<vk::WriteDescriptorSet<'_>> = Vec::with_capacity(writes.len());
        for write in writes {
            updated.push(write.dst_set(set));
        }
        device.update_descriptor_sets(&updated, &[]);
        device.cmd_bind_descriptor_sets(commands, bind_point, pipeline_layout, 0, &[set], &[]);
        Ok(())
    }
}

enum DescriptorPusher {
    Push(ash::khr::push_descriptor::Device),
    Pool(PoolAllocator),
}

impl DescriptorPusher {
    fn is_push(&self) -> bool {
        matches!(self, Self::Push(_))
    }

    fn ensure_ready(&mut self, device: &ash::Device) -> Result<(), String> {
        if let Self::Pool(alloc) = self {
            alloc.ensure_current_pool(device)?;
        }
        Ok(())
    }

    unsafe fn push_or_bind(
        &mut self,
        device: &ash::Device,
        commands: vk::CommandBuffer,
        bind_point: vk::PipelineBindPoint,
        pipeline_layout: vk::PipelineLayout,
        set_layout: vk::DescriptorSetLayout,
        writes: &[vk::WriteDescriptorSet<'_>],
    ) -> Result<(), String> {
        match self {
            Self::Push(push) => {
                push.cmd_push_descriptor_set(commands, bind_point, pipeline_layout, 0, writes);
                Ok(())
            }
            Self::Pool(alloc) => alloc.allocate_and_bind(
                device,
                commands,
                bind_point,
                pipeline_layout,
                set_layout,
                writes,
            ),
        }
    }

    fn take_current(&mut self) -> Vec<vk::DescriptorPool> {
        match self {
            Self::Push(_) => Vec::new(),
            Self::Pool(alloc) => std::mem::take(&mut alloc.current),
        }
    }

    fn return_spare(&mut self, device: &ash::Device, pools: &mut Vec<vk::DescriptorPool>) -> Result<(), String> {
        if let Self::Pool(alloc) = self {
            for pool in pools.drain(..) {
                // SAFETY: caller waited on the batch fence that used this pool.
                unsafe {
                    device
                        .reset_descriptor_pool(pool, vk::DescriptorPoolResetFlags::empty())
                        .map_err(vk_error("reset a descriptor pool"))?;
                }
                alloc.spare.push(pool);
            }
        } else {
            pools.clear();
        }
        Ok(())
    }

    unsafe fn destroy(&mut self, device: &ash::Device) {
        if let Self::Pool(alloc) = self {
            for pool in alloc.current.drain(..).chain(alloc.spare.drain(..)) {
                device.destroy_descriptor_pool(pool, None);
            }
        }
    }
}

/// a display transfer's registers, taken apart.
pub(crate) struct Transfer {
    pub(crate) input: u32,
    pub(crate) output: u32,
    pub(crate) input_width: u32,
    pub(crate) output_width: u32,
    pub(crate) output_height: u32,
    /// the pixels written, width and height.
    pub(crate) copy: (u32, u32),
    /// the input pixels averaged into each output pixel, across and down.
    pub(crate) scale: (u32, u32),
    pub(crate) flip: bool,
    pub(crate) input_linear: bool,
    pub(crate) output_tiled: bool,
    pub(crate) input_format: ColorFormat,
    pub(crate) output_format: ColorFormat,
}

/// a compute pipeline, the shader and what it takes.
struct Compute {
    shader: vk::ShaderModule,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
}

/// a buffer only the GPU uses.
struct Local {
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    size: u64,
}

/// a texture copied from a surface the GPU drew.
struct Copied {
    image: Image,
    surface: usize,
    /// the surface's generation when it was copied.
    generation: u64,
    /// the texture as memory held it, for the rows past the surface when
    /// it reaches past its last row.
    memory: Option<Arc<[[u8; 4]]>>,
    used: u64,
}

struct Texture {
    image: Image,
    /// holds the decoded texels the key points at, so the key stays theirs.
    _texels: Arc<[[u8; 4]]>,
    smallest: u32,
    used: u64,
}

/// An HD replacement `vk::Image` suballocated from [`Hardware::replaced_slabs`]
/// (or backed by a dedicated allocation when a single image exceeds `SLAB_SIZE`).
/// Kept distinct from [`Image`] so slab-backed images can never be passed to
/// `destroy_image()` (which unconditionally calls `vkFreeMemory`).
struct ReplacedImage {
    image: vk::Image,
    view: vk::ImageView,
    alloc: SlabAllocation<vk::DeviceMemory>,
}

/// a texture pack's picture, drawn with for every texture it replaces.
struct Replaced {
    image: ReplacedImage,
    bytes: u64,
    used: u64,
    width: u32,
    height: u32,
    levels: u32,
}

impl Replaced {
    /// the smallest of its sizes a texture of this size is drawn with, the
    /// one nearest the texture's own and no smaller, so that what a game
    /// shows at a distance stays as it was, and alpha tested leaves and
    /// fences do not thin out as smaller sizes average them away.
    fn smallest(&self, (width, height): (u32, u32)) -> u32 {
        let times = (self.width / width.max(1)).min(self.height / height.max(1));
        times.max(1).ilog2().min(self.levels - 1)
    }
}

/// how long a batch spends uploading texture pack pictures, and how many
/// bytes of them it uploads, past the first picture, so that a scene's
/// pictures coming in at once are spread over a few frames rather than hold
/// one up.
const REPLACING_TIME: std::time::Duration = std::time::Duration::from_millis(4);
const REPLACING_BYTES: u64 = 64 << 20;

/// pictures up to this size are staged in the ring rather than a separate
/// staging buffer (well within `RING_FLUSH = 32 MiB`, covering 1024x1024 and
/// 2048x1024 RGBA8 mip chains with zero per-texture staging allocation).
const RING_PICTURE: u64 = 16 << 20;

/// Maximum number of reusable host-visible staging buffers kept for >`RING_PICTURE`
/// HD texture uploads; extra concurrent uploads fall back to one-shot staging.
const MAX_REUSABLE_PICTURE_STAGING: usize = 2;

/// batches a picture goes unused before background housekeeping trims it when
/// cache usage exceeds 7/8 of the effective budget.
const REPLACED_IDLE: u64 = 60;

/// batches a picture read for a texture no longer drawn waits to be
/// uploaded before the memory it takes goes.
const WAITING_IDLE: u64 = 120;

/// batches pictures wait to be read and uploaded after the GPU had no
/// memory for one and nothing off-screen could be evicted.
const REPLACING_PAUSE: u64 = 60;

/// batches between gradual OOM budget cap recovery steps when no further OOMs occur.
const OOM_RECOVER_INTERVAL: u64 = 120;
const OOM_RECOVER_STEP: u64 = 128 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct PipelineKey {
    /// the blend function register, when blending.
    blend: Option<u32>,
    /// the logic op, when one other than copy is in use.
    logic_op: Option<LogicOp>,
    /// red, green, blue and alpha writes, one bit each.
    mask: u32,
    depth: bool,
    /// whether hardware Phong Tessellation (`tess.tesc` + `tess.tese`, `PATCH_LIST`) is active.
    tess: bool,
    vertex: VertexStage,
    /// the fragment shader's specialization constants, what decides its
    /// shape, the combiners, the units, lighting, the alpha test, depth.
    fragment: [u32; FRAGMENT_CONSTANTS],
}

/// the fragment shader's specialization constants, as raster.frag numbers
/// them, the last one making it the generic shader.
const FRAGMENT_CONSTANTS: usize = 32;

/// the constant that makes raster.frag the generic shader.
const DYNAMIC_CONSTANT: usize = 29;

/// the generic fragment shader's specialization, which reads what the
/// others have as constants from the draw's registers.
const GENERIC: [u32; FRAGMENT_CONSTANTS] = {
    let mut constants = [0; FRAGMENT_CONSTANTS];
    constants[DYNAMIC_CONSTANT] = 1;
    constants
};

/// the generic fragment shader for a draw's constants. it keeps whether
/// lighting and the procedural texture are on as constants, a lot of code
/// it goes without when they are off, which costs a lot on a small GPU, and
/// which build of the shader it is.
fn generic(fragment: &[u32; FRAGMENT_CONSTANTS]) -> [u32; FRAGMENT_CONSTANTS] {
    let mut generic = GENERIC;
    generic[25] = fragment[25] & 0x400;
    generic[26] = fragment[26];
    generic[28] = fragment[28] & WRITES_DEPTH;
    generic
}

/// the bit of the depth mode constant for the build of raster.frag that
/// works depth out itself.
const WRITES_DEPTH: u32 = 4;

/// the state draws set as they go rather than their pipelines hold, when
/// the device can, so that draws differing only in it share a pipeline.
/// the generic pipelines are then few enough to make them all at the start,
/// rather than each on the draw that first needs it, which stalled the game
/// for as long as the driver took, up to a third of a second.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Dynamic {
    /// hardware depth clamping is enabled (false uses `PORTABLE_VERTEX_SPIRV` clamp).
    pub(crate) depth_clamp: bool,
    /// blending on or off, its equation, and the color write mask.
    pub(crate) blend: bool,
    /// the logic op on or off, and which.
    pub(crate) logic_op: bool,
    /// pipelines linked from libraries made apart, see Libraries.
    pub(crate) libraries: bool,
}

/// a key on disk: the blend register and whether it blends, the logic op
/// as one more than its number or none, depth, the vertex stage, the write
/// mask, then the fragment constants, all little endian.
const KEY_BYTES: usize = 12 + 4 * FRAGMENT_CONSTANTS;

/// where the pipelines a title used are listed, beside its cache.
fn keys_path(cache: &std::path::Path) -> std::path::PathBuf {
    // the keys grew with the lighting's constants, a list of the old size
    // is left alone
    cache.with_extension("keys32")
}

/// a key as it is kept, none for a translated program's, whose module is
/// made anew each run.
fn key_bytes(key: &PipelineKey) -> Option<[u8; KEY_BYTES]> {
    let vertex = match key.vertex {
        VertexStage::Placed => 0,
        VertexStage::Interpreted => 1,
        VertexStage::Translated(_) => return None,
    };
    Some(key_bytes_as(key, vertex))
}

/// a key as it is kept, its vertex stage written as given.
fn key_bytes_as(key: &PipelineKey, vertex: u8) -> [u8; KEY_BYTES] {
    let mut bytes = [0; KEY_BYTES];
    bytes[..4].copy_from_slice(&key.blend.unwrap_or(0).to_le_bytes());
    bytes[4] = key.blend.is_some() as u8;
    bytes[5] = key.logic_op.and_then(|op| LogicOp::ALL.iter().position(|&each| each == op)).map_or(0, |index| index as u8 + 1);
    bytes[6] = (key.depth as u8) | ((key.tess as u8) << 1);
    bytes[7] = vertex;
    bytes[8..12].copy_from_slice(&key.mask.to_le_bytes());
    for (at, constant) in bytes[12..].chunks_exact_mut(4).zip(key.fragment) {
        at.copy_from_slice(&constant.to_le_bytes());
    }
    bytes
}

/// a translated program's key on disk: fingerprint, entry, semantics.
const PROGRAM_KEY_BYTES: usize = 12 + 4 * SEMANTICS;

fn program_key_bytes(key: &ProgramKey) -> [u8; PROGRAM_KEY_BYTES] {
    let mut bytes = [0; PROGRAM_KEY_BYTES];
    bytes[..8].copy_from_slice(&key.0.to_le_bytes());
    bytes[8..12].copy_from_slice(&key.1.to_le_bytes());
    for (at, semantic) in bytes[12..].chunks_exact_mut(4).zip(key.2) {
        at.copy_from_slice(&semantic.to_le_bytes());
    }
    bytes
}

fn program_key_from_bytes(bytes: &[u8]) -> ProgramKey {
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let mut semantics = [0; SEMANTICS];
    for (semantic, at) in semantics.iter_mut().zip((12..PROGRAM_KEY_BYTES).step_by(4)) {
        *semantic = word(at);
    }
    (u64::from_le_bytes(bytes[..8].try_into().unwrap()), word(8), semantics)
}

/// where the pipelines with a translated vertex stage are listed, each a
/// key (its vertex stage left out) and the program's key.
fn translated_keys_path(cache: &std::path::Path) -> std::path::PathBuf {
    cache.with_extension("keystr")
}

/// where the translated programs are kept, by the build of the translator,
/// whose change makes them anew.
fn programs_dir(cache: &std::path::Path) -> std::path::PathBuf {
    static BUILD: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let build = *BUILD.get_or_init(|| {
        [&include_bytes!("../shader/glsl.rs")[..], &include_bytes!("../shader/isa.rs")[..], &include_bytes!("../shader/mod.rs")[..]]
            .iter()
            .flat_map(|bytes| bytes.iter())
            .fold(0xCBF2_9CE4_8422_2325u64, |hash, &byte| (hash ^ byte as u64).wrapping_mul(0x0100_0000_01B3))
            ^ SEMANTICS as u64
    });
    cache.with_extension("programs").join(format!("{build:016X}"))
}

/// keeps a translated program: its key, its source and its SPIR-V.
fn store_translation(dir: &std::path::Path, key: &ProgramKey, source: &str, words: &[u32]) {
    let semantics = program_key_bytes(key)[12..].iter().fold(0xCBF2_9CE4_8422_2325u64, |hash, &byte| (hash ^ byte as u64).wrapping_mul(0x0100_0000_01B3));
    let path = dir.join(format!("{:016X}-{}-{semantics:016X}.spv", key.0, key.1));
    if path.exists() {
        return;
    }
    let mut bytes = Vec::with_capacity(PROGRAM_KEY_BYTES + 4 + source.len() + words.len() * 4);
    bytes.extend_from_slice(&program_key_bytes(key));
    bytes.extend_from_slice(&(source.len() as u32).to_le_bytes());
    bytes.extend_from_slice(source.as_bytes());
    bytes.extend(words.iter().flat_map(|word| word.to_le_bytes()));
    // written aside first, so a run cut short leaves no half of one
    let partial = path.with_extension("part");
    let written = std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(&partial, &bytes))
        .and_then(|()| std::fs::rename(&partial, &path));
    if let Err(error) = written {
        log::warn!("could not keep translated program {:016X} in {}, {error}", key.0, dir.display());
    }
}

/// the translated programs kept in a directory, each with its source and
/// SPIR-V.
fn read_translations(dir: &std::path::Path) -> Vec<(ProgramKey, String, Vec<u32>)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if path.extension()? != "spv" {
                return None;
            }
            let bytes = std::fs::read(&path).ok()?;
            let length = u32::from_le_bytes(bytes.get(PROGRAM_KEY_BYTES..PROGRAM_KEY_BYTES + 4)?.try_into().ok()?) as usize;
            let start = PROGRAM_KEY_BYTES + 4;
            let source = std::str::from_utf8(bytes.get(start..start + length)?).ok()?.to_owned();
            let rest = &bytes[start + length..];
            if rest.is_empty() || rest.len() % 4 != 0 {
                return None;
            }
            let words = rest.chunks_exact(4).map(|word| u32::from_le_bytes(word.try_into().unwrap())).collect();
            Some((program_key_from_bytes(&bytes), source, words))
        })
        .collect()
}

/// the pipelines with a translated vertex stage the title used before, each
/// once, their vertex stage to be filled in from the program's key.
fn read_translated_keys(cache: &std::path::Path) -> Vec<(PipelineKey, ProgramKey)> {
    let bytes = std::fs::read(translated_keys_path(cache)).unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    bytes
        .chunks_exact(KEY_BYTES + PROGRAM_KEY_BYTES)
        .filter_map(|record| {
            // read as an interpreted one, the stage put right by the caller
            let mut key_part = [0; KEY_BYTES];
            key_part.copy_from_slice(&record[..KEY_BYTES]);
            key_part[7] = 1;
            Some((key_from_bytes(&key_part)?, program_key_from_bytes(&record[KEY_BYTES..])))
        })
        .filter(|record| seen.insert(*record))
        .collect()
}

fn key_from_bytes(bytes: &[u8]) -> Option<PipelineKey> {
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let vertex = match bytes[7] {
        0 => VertexStage::Placed,
        1 => VertexStage::Interpreted,
        _ => return None,
    };
    let logic_op = match bytes[5] {
        0 => None,
        n => Some(*LogicOp::ALL.get(n as usize - 1)?),
    };
    let mut fragment = [0; FRAGMENT_CONSTANTS];
    for (constant, at) in fragment.iter_mut().zip((12..bytes.len()).step_by(4)) {
        *constant = word(at);
    }
    let blend = (bytes[4] != 0).then(|| word(0));
    Some(PipelineKey { blend, logic_op, mask: word(8), depth: (bytes[6] & 1) != 0, tess: (bytes[6] & 2) != 0, vertex, fragment })
}

/// Portable GPU-independent PICA200 fixed-function pipeline keys pre-recorded
/// for Kid Icarus: Uprising (USA `0004000000030100` & Europe `0004000000030200`,
/// `VertexStage::Placed`).
/// Contains zero Nintendo shader code — only numeric PICA200 combiner state so
/// the background Vulkan compiler warms up the Switch NVK pipeline cache at boot.
const KIU_USA_BAKED_KEYS: &[u8] = include_bytes!("../kiu_usa_pipelines.keys32");

/// the pipelines a title used before, from the list beside its cache, each
/// once, none when there is no list or it is unreadable.
///
/// `use_baked` should only be true when `dynamic.blend` is enabled: the baked
/// KIU pipeline keys omit static blend state (`blend: None`), so queuing 493
/// of them on drivers without `VK_EXT_extended_dynamic_state3` (such as macOS
/// MoltenVK) clogs background compilation with keys that never match blended draws.
fn read_keys(cache: &std::path::Path, use_baked: bool) -> Vec<PipelineKey> {
    let bytes = std::fs::read(keys_path(cache)).unwrap_or_default();
    // the list from before the lighting's constants, its keys without them
    let old = std::fs::read(cache.with_extension("keys")).unwrap_or_default();
    let is_kiu_cache = matches!(
        cache.file_name().and_then(|n| n.to_str()),
        Some("0004000000030100.bin" | "0004000000030200.bin" | "0004000000030000.bin")
    );
    let baked: &[u8] = if use_baked && is_kiu_cache {
        KIU_USA_BAKED_KEYS
    } else {
        &[]
    };
    let mut seen = std::collections::HashSet::new();
    // Reversed baked keys go after on-disk keys so Title/Menu pipelines land at
    // the top of the compiler's LIFO queue and warm up first on a fresh install.
    old.chunks_exact(OLD_KEY_BYTES)
        .filter_map(key_from_bytes)
        .chain(bytes.chunks_exact(KEY_BYTES).filter_map(key_from_bytes))
        .chain(baked.chunks_exact(KEY_BYTES).rev().filter_map(key_from_bytes))
        .filter(|key| seen.insert(*key))
        .collect()
}

/// a key on disk before the lighting's two constants.
const OLD_KEY_BYTES: usize = 12 + 4 * 30;

fn generic_keys(shades: bool) -> Vec<PipelineKey> {
    let vertices: &[VertexStage] = if shades { &[VertexStage::Interpreted, VertexStage::Placed] } else { &[VertexStage::Placed] };
    let mut keys = Vec::new();
    for &vertex in vertices {
        for depth in [true, false] {
            for lighting in [0, 1] {
                for procedural in [0, 0x400] {
                    for writes in [0, WRITES_DEPTH] {
                        let mut fragment = GENERIC;
                        fragment[25] = procedural;
                        fragment[26] = lighting;
                        fragment[28] = writes;
                        keys.push(PipelineKey { blend: None, logic_op: None, mask: 0xF, depth, tess: false, vertex, fragment });
                    }
                }
            }
        }
    }
    keys
}

/// Core generic stand-in pipelines for devices without `VK_EXT_extended_dynamic_state3`
/// (e.g. Android Mali, older stock Adreno, Android Emulator `gfxstream`, macOS MoltenVK).
/// Covers the 4 universal 3DS blend equations so first-time transparent/additive effects
/// do not stall the render thread compiling generic ubershaders synchronously on draw.
fn generic_keys_static_blend(shades: bool) -> Vec<PipelineKey> {
    const BLEND_SRC_ALPHA_INV: u32 = (6 << 16) | (7 << 20) | (6 << 24) | (7 << 28);
    const BLEND_SRC_ALPHA_ONE: u32 = (6 << 16) | (1 << 20) | (6 << 24) | (1 << 28);
    const BLEND_ONE_INV_SRC_ALPHA: u32 = (1 << 16) | (7 << 20) | (1 << 24) | (7 << 28);
    let blends = [
        None,
        Some(BLEND_SRC_ALPHA_INV),
        Some(BLEND_SRC_ALPHA_ONE),
        Some(BLEND_ONE_INV_SRC_ALPHA),
    ];
    let vertices: &[VertexStage] = if shades {
        &[VertexStage::Interpreted, VertexStage::Placed]
    } else {
        &[VertexStage::Placed]
    };
    let mut keys = Vec::with_capacity(blends.len() * vertices.len() * 4);
    for &blend in &blends {
        for &vertex in vertices {
            for depth in [true, false] {
                for lighting in [0, 1] {
                    let mut fragment = GENERIC;
                    fragment[25] = 0;
                    fragment[26] = lighting;
                    fragment[28] = 0;
                    keys.push(PipelineKey { blend, logic_op: None, mask: 0xF, depth, tess: false, vertex, fragment });
                }
            }
        }
    }
    keys
}

/// what the PICA's blend function register asks for.
fn blend_equation(config: u32) -> vk::ColorBlendEquationEXT {
    let factor = |raw: u32| {
        if raw & 0xF == 15 {
            vk::BlendFactor::ONE
        } else {
            // the PICA numbers its factors the way Vulkan does
            vk::BlendFactor::from_raw((raw & 0xF) as i32)
        }
    };
    let equation = |raw: u32| {
        if raw & 7 > 4 {
            vk::BlendOp::ADD
        } else {
            vk::BlendOp::from_raw((raw & 7) as i32)
        }
    };
    vk::ColorBlendEquationEXT::default()
        .color_blend_op(equation(config))
        .alpha_blend_op(equation(config >> 8))
        .src_color_blend_factor(factor(config >> 16))
        .dst_color_blend_factor(factor(config >> 20))
        .src_alpha_blend_factor(factor(config >> 24))
        .dst_alpha_blend_factor(factor(config >> 28))
}

/// the build of raster.frag a pipeline runs, of the one leaving depth to
/// the rasterizer and the one working it out.
fn fragment_module([plain, writing]: [vk::ShaderModule; 2], key: &PipelineKey) -> vk::ShaderModule {
    if key.fragment[28] & WRITES_DEPTH != 0 {
        writing
    } else {
        plain
    }
}

/// what a draw's vertices go through on the GPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum VertexStage {
    /// triangles the CPU shaded and placed, raster.vert passing them on.
    Placed,
    /// the title's program interpreted, shade.vert.
    Interpreted,
    /// the title's program translated into a module of its own.
    Translated(vk::ShaderModule),
}

/// a program translated, by its fingerprint, its entry point and where
/// its outputs go, what the translation is made from.
type ProgramKey = (u64, u32, [u32; SEMANTICS]);

/// how far a program's translation got.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Translation {
    /// the compiler is on it.
    Pending,
    /// it stays interpreted.
    Failed,
    Done(vk::ShaderModule),
}

/// work for the compiler thread.
enum Job {
    /// a program to translate, and where to keep it.
    Translate(ProgramKey, Arc<Program>, Option<Arc<std::path::Path>>),
    /// a vertex program and the geometry program after it to translate
    /// as one, and where to keep it.
    TranslateGeometry(ProgramKey, Arc<Program>, Arc<Program>, u32, glsl::GeometryLayout, Option<Arc<std::path::Path>>),
    /// a pipeline to compile, with its vertex shader's module, and whether
    /// it is a startup warmup job (rebuilding driver libraries from cache).
    Compile(PipelineKey, vk::ShaderModule, bool),
}

/// what the compiler thread made of a job.
enum Made {
    /// the SPIR-V and the source it came from, which programs that run
    /// the same share a module by.
    Translated(ProgramKey, Result<(Vec<u32>, String), String>),
    Compiled(PipelineKey, Result<vk::Pipeline, String>),
}

/// the jobs waiting for the compiler threads, translations first, as they
/// are quick and pipelines wait for them, then the generic pipelines made at
/// the start, which draws fall back on, then the pipelines asked for last,
/// as those are what is being drawn now, and whether the threads should stop.
struct Queue {
    translations: VecDeque<Job>,
    generic: VecDeque<Job>,
    compiles: Vec<Job>,
    new_keys: Vec<u8>,
    new_translated_keys: Vec<u8>,
    stopped: bool,
    /// pipelines compiled since the cache was last kept on disk, and when
    /// that was, which a thread with nothing else to do sees to.
    compiled: usize,
    saved: std::time::Instant,
}

/// threads translating programs and compiling pipelines, which takes the
/// driver up to seconds for one. draws go on meanwhile through pipelines
/// that draw the same, rather than stall.
struct Compiler {
    queue: Arc<(Mutex<Queue>, Condvar)>,
    made: mpsc::Receiver<Made>,
    /// the jobs queued and not made yet.
    outstanding: usize,
    /// the pipelines asked for, each only once.
    asked: QuickSet<PipelineKey>,
    threads: Vec<thread::JoinHandle<()>>,
}

impl Compiler {
    /// the threads, compiling with a cache, a layout and a fragment shader
    /// that outlive them. a slow driver takes a long while over a scene's
    /// pipelines, which are drawn through the slower generic shader until
    /// then, so there is one for each core the emulation and the driver
    /// leave, up to three.
    fn start(
        device: ash::Device,
        cache: vk::PipelineCache,
        kept: Option<Arc<std::path::Path>>,
        layout: vk::PipelineLayout,
        fragments: [vk::ShaderModule; 2],
        tess_shaders: Option<[vk::ShaderModule; 2]>,
        dynamic: Dynamic,
        depth_format: vk::Format,
        libraries: Option<Arc<Libraries>>,
    ) -> Compiler {
        let waiting = Queue {
            translations: VecDeque::new(),
            generic: VecDeque::new(),
            compiles: Vec::new(),
            new_keys: Vec::new(),
            new_translated_keys: Vec::new(),
            stopped: false,
            compiled: 0,
            saved: std::time::Instant::now(),
        };
        let queue = Arc::new((Mutex::new(waiting), Condvar::new()));
        let (sent, made) = mpsc::channel();
        let count = if cfg!(target_os = "horizon") {
            2
        } else if cfg!(target_os = "macos") {
            // Keep 2–3 background Metal PSO compiles in flight without
            // saturating M1/M2 P-cores and starving CPU vertex-shading workers.
            thread::available_parallelism().map_or(2, |cores| cores.get().saturating_sub(2).clamp(2, 3))
        } else if cfg!(target_os = "android") {
            thread::available_parallelism().map_or(2, |cores| cores.get().saturating_sub(2).clamp(2, 4))
        } else {
            thread::available_parallelism().map_or(1, |cores| cores.get().saturating_sub(2).clamp(1, 3))
        };
        let threads = (0..count)
            .map_while(|index| {
                let (jobs, sent, device, kept) = (queue.clone(), sent.clone(), device.clone(), kept.clone());
                let libraries = libraries.clone();
                thread::Builder::new()
                    .name("shader compiler".into())
                    .spawn(move || {
                        // the frontend puts it where cores are idle: at the
                        // priority of the threads drawing, it waited seconds
                        // for them, pipelines a tenth of a second's work
                        crate::thread_role("compiler", index);
                        let libraries = libraries.as_deref();
                        compile(&jobs, &sent, &device, cache, kept.as_deref(), layout, fragments, tess_shaders, dynamic, depth_format, libraries)
                    })
                    .ok()
            })
            .collect();
        Compiler { queue, made, outstanding: 0, asked: QuickSet::default(), threads }
    }

    /// queues a generic pipeline ahead of the pipelines asked for, unless
    /// there are no threads, when it is not made until a draw needs it.
    fn send_generic(&mut self, job: Job) {
        if self.threads.is_empty() {
            return;
        }
        let (queue, ready) = &*self.queue;
        queue.lock().unwrap_or_else(PoisonError::into_inner).generic.push_back(job);
        ready.notify_one();
        self.outstanding += 1;
    }

    /// queues a batch of already-deduplicated compile jobs in one lock.
    fn send_batch(&mut self, jobs: Vec<Job>) -> Vec<Job> {
        if self.threads.is_empty() || jobs.is_empty() {
            return jobs;
        }
        let (queue, ready) = &*self.queue;
        let mut waiting = queue.lock().unwrap_or_else(PoisonError::into_inner);
        self.outstanding += jobs.len();
        waiting.compiles.extend(jobs);
        drop(waiting);
        ready.notify_all();
        Vec::new()
    }

    /// queues a job for the threads, or gives it back when there are none.
    fn send(&mut self, job: Job) -> Option<Job> {
        if self.threads.is_empty() {
            return Some(job);
        }
        let (queue, ready) = &*self.queue;
        let mut waiting = queue.lock().unwrap_or_else(PoisonError::into_inner);
        match job {
            Job::Translate(..) | Job::TranslateGeometry(..) => waiting.translations.push_back(job),
            Job::Compile(key, _, _) => {
                let before = waiting.compiles.len();
                waiting.compiles.retain(|queued| !matches!(queued, Job::Compile(k, _, _) if *k == key));
                self.outstanding -= before - waiting.compiles.len();
                waiting.compiles.push(job);
            }
        }
        ready.notify_one();
        self.outstanding += 1;
        None
    }

    /// queues pipeline key bytes for the threads to append to disk when idle.
    fn remember(&self, bytes: &[u8], translated: &[u8]) -> bool {
        if self.threads.is_empty() {
            return false;
        }
        let (queue, ready) = &*self.queue;
        let mut waiting = queue.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.new_keys.extend_from_slice(bytes);
        waiting.new_translated_keys.extend_from_slice(translated);
        ready.notify_one();
        true
    }

    /// waits for the jobs the threads are on and drops the rest, giving
    /// back the pipelines they made that no one took, and whether any new
    /// pipelines were compiled since the last cache save.
    fn finish(&mut self, kept: Option<&std::path::Path>) -> (Vec<vk::Pipeline>, bool) {
        let (queue, ready) = &*self.queue;
        let mut waiting = queue.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.stopped = true;
        waiting.translations.clear();
        waiting.generic.clear();
        waiting.compiles.clear();
        let bytes = std::mem::take(&mut waiting.new_keys);
        let translated = std::mem::take(&mut waiting.new_translated_keys);
        ready.notify_all();
        drop(waiting);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
        let dirty = queue.lock().unwrap_or_else(PoisonError::into_inner).compiled > 0;
        if let Some(path) = kept {
            flush_keys(path, &bytes, &translated);
        }
        let made = self.made.try_iter().filter_map(|made| match made {
            Made::Compiled(_, Ok(pipeline)) => Some(pipeline),
            _ => None,
        });
        (made.collect(), dirty)
    }
}

/// appends newly noted pipeline keys to the lists beside the cache on disk.
fn flush_keys(cache: &std::path::Path, bytes: &[u8], translated: &[u8]) {
    // Serialize appends across compiler threads: Horizon's FAT32 fs:USER rejects
    // concurrent writable opens of the same file with EIO (os error 5).
    static KEYS_LOCK: Mutex<()> = Mutex::new(());
    let _guard = KEYS_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    for (path, slice) in [(keys_path(cache), bytes), (translated_keys_path(cache), translated)] {
        if slice.is_empty() {
            continue;
        }
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::OpenOptions::new().create(true).append(true).open(&path))
            .and_then(|mut file| {
                use std::io::Write;
                file.write_all(slice)
            });
        if let Err(error) = written {
            log::warn!("could not keep the pipelines used in {}, {error}", path.display());
        }
    }
}

/// what a compiler thread does until it is told to stop, jobs as they come,
/// and keeping the cache on disk now and then when there are none.
#[allow(clippy::too_many_arguments)]
fn compile(
    jobs: &(Mutex<Queue>, Condvar),
    sent: &mpsc::Sender<Made>,
    device: &ash::Device,
    cache: vk::PipelineCache,
    kept: Option<&std::path::Path>,
    layout: vk::PipelineLayout,
    fragments: [vk::ShaderModule; 2],
    tess_shaders: Option<[vk::ShaderModule; 2]>,
    dynamic: Dynamic,
    depth_format: vk::Format,
    libraries: Option<&Libraries>,
) {
    let (queue, ready) = jobs;
    let lock = || queue.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        let mut waiting = lock();
        let job = loop {
            if waiting.stopped {
                return;
            }
            if let Some(job) =
                waiting.translations.pop_front().or_else(|| waiting.generic.pop_front()).or_else(|| waiting.compiles.pop())
            {
                break job;
            }
            if !waiting.new_keys.is_empty() || !waiting.new_translated_keys.is_empty() {
                let bytes = std::mem::take(&mut waiting.new_keys);
                let translated = std::mem::take(&mut waiting.new_translated_keys);
                drop(waiting);
                if let Some(path) = kept {
                    flush_keys(path, &bytes, &translated);
                }
                waiting = lock();
                continue;
            }
            if waiting.compiled == 0 {
                waiting = ready.wait(waiting).unwrap_or_else(PoisonError::into_inner);
            } else if let Some(left) = SAVE_EVERY.checked_sub(waiting.saved.elapsed()).filter(|left| !left.is_zero()) {
                waiting = ready.wait_timeout(waiting, left).unwrap_or_else(PoisonError::into_inner).0;
            } else {
                // the others find nothing to keep meanwhile
                (waiting.compiled, waiting.saved) = (0, std::time::Instant::now());
                drop(waiting);
                if let Some(path) = kept {
                    save_pipeline_cache(device, cache, path);
                }
                waiting = lock();
            }
        };
        drop(waiting);
        let (made, compiled_new) = work(job, device, cache, layout, fragments, tess_shaders, dynamic, depth_format, libraries);
        if compiled_new {
            lock().compiled += 1;
        }
        if sent.send(made).is_err() {
            return;
        }
    }
}

/// a job done, on the compiler thread or, when waiting for it, on the
/// caller's. Returns `(made, compiled_new)` where `compiled_new` is true only
/// when a pipeline missed the driver's pipeline cache and had to be compiled.
fn work(
    job: Job,
    device: &ash::Device,
    cache: vk::PipelineCache,
    layout: vk::PipelineLayout,
    fragments: [vk::ShaderModule; 2],
    tess_shaders: Option<[vk::ShaderModule; 2]>,
    dynamic: Dynamic,
    depth_format: vk::Format,
    libraries: Option<&Libraries>,
) -> (Made, bool) {
    let started = std::time::Instant::now();
    match job {
        Job::Translate(key, program, keep) => {
            // a panic is a bug in the translation, which the interpreter
            // can cover for
            let source = std::panic::catch_unwind(|| glsl::translate(&program, key.1, &key.2))
                .unwrap_or_else(|_| Err("the translation panicked".to_owned()));
            // ZAKURO_DUMP_GLSL=<dir>: every translated source written there
            if let (Ok(source), Some(dir)) = (&source, std::env::var_os("ZAKURO_DUMP_GLSL")) {
                let path = std::path::Path::new(&dir).join(format!("{:016X}_{}.vert", key.0, key.1));
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::fs::write(&path, source);
                let words: Vec<u8> = program.words().iter().flat_map(|word| word.to_le_bytes()).collect();
                let _ = std::fs::write(path.with_extension("bin"), words);
                log::info!(
                    target: "zakuro_gpu::programs",
                    "program {:016X} from {}: {} bytes of GLSL, {}",
                    key.0,
                    key.1,
                    source.len(),
                    if source.contains("switch (pc)") { "dispatched" } else { "straight" }
                );
            }
            let made = source.and_then(|source| Ok((glsl::compile(&source)?, source)));
            if let (Ok((words, source)), Some(dir)) = (&made, &keep) {
                store_translation(dir, &key, source, words);
            }
            match &made {
                Ok(_) => log::debug!(
                    target: "zakuro_gpu::programs",
                    "translated program {:016X} from {} in {:.1} ms",
                    key.0,
                    key.1,
                    started.elapsed().as_secs_f64() * 1000.0
                ),
                Err(error) => log::debug!(
                    target: "zakuro_gpu::programs",
                    "program {:016X} from {} stays interpreted, {error}",
                    key.0,
                    key.1
                ),
            }
            (Made::Translated(key, made), false)
        }
        Job::TranslateGeometry(key, vertex, geometry, geometry_entry, layout, keep) => {
            let source = std::panic::catch_unwind(|| glsl::translate_geometry(&vertex, key.1, &geometry, geometry_entry, &layout, &key.2))
                .unwrap_or_else(|_| Err("the translation panicked".to_owned()));
            let made = source.and_then(|source| Ok((glsl::compile(&source)?, source)));
            match &made {
                Ok((_, source)) => {
                    log::info!(
                        target: "zakuro_gpu::programs",
                        "geometry program from {geometry_entry} after vertex program from {}: {} slots, {} bytes of GLSL, in {:.1} ms",
                        key.1,
                        layout.slots,
                        source.len(),
                        started.elapsed().as_secs_f64() * 1000.0
                    );
                    if let (Ok((words, source)), Some(dir)) = (&made, &keep) {
                        store_translation(dir, &key, source, words);
                    }
                }
                Err(error) => log::info!(target: "zakuro_gpu::programs", "geometry program from {geometry_entry} stays on the CPU, {error}"),
            }
            (Made::Translated(key, made), false)
        }
        Job::Compile(key, module, warmup) => {
            let modules = [module, fragment_module(fragments, &key)];
            let made = build_pipeline(
                device,
                cache,
                layout,
                modules,
                tess_shaders,
                &key,
                vk::PipelineCreateFlags::empty(),
                dynamic,
                depth_format,
                libraries,
            );
            let took = started.elapsed();
            // Warmup jobs rebuild in-memory Libraries parts from the on-disk vkPipelineCache
            // (<2 ms per part on NVK); only mark dirty if a runtime miss occurred or a warmup
            // job actually missed the driver cache (>=20 ms).
            let compiled_new = made.is_ok() && (!warmup || took.as_millis() >= 20);
            if took.as_millis() > 250 {
                log::info!(
                    target: "zakuro_gpu::pipelines",
                    "slow compile: {} ms, {} vertex stage, lit {}, blend {}, logic op {}",
                    took.as_millis(),
                    match key.vertex {
                        VertexStage::Translated(_) => "translated",
                        VertexStage::Placed => "placed",
                        _ => "other",
                    },
                    key.fragment[30] != 0,
                    key.blend.is_some(),
                    key.logic_op.is_some(),
                );
            }
            note_compile(took, matches!(key.vertex, VertexStage::Translated(_)));
            (Made::Compiled(key, made), compiled_new)
        }
    }
}

/// how long pipelines take to compile, logged every 25 of them: the count,
/// the mean and the slowest, and how many took over 100 ms (a miss in the
/// driver's cache rather than a hit), with translated vertex stages apart.
fn note_compile(took: std::time::Duration, translated: bool) {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    static STATS: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
    let at = if translated { 4 } else { 0 };
    let micros = took.as_micros() as u64;
    let count = STATS[at].fetch_add(1, Relaxed) + 1;
    STATS[at + 1].fetch_add(micros, Relaxed);
    STATS[at + 2].fetch_max(micros, Relaxed);
    STATS[at + 3].fetch_add((micros > 100_000) as u64, Relaxed);
    if count % 25 == 0 {
        let [count, total, most, slow] = [0, 1, 2, 3].map(|i| STATS[at + i].swap(0, Relaxed));
        log::info!(
            target: "zakuro_gpu::pipelines",
            "compile times, {count} {} pipelines: mean {:.1} ms, slowest {:.1} ms, {slow} over 100 ms",
            if translated { "translated" } else { "interpreted" },
            total as f64 / count as f64 / 1000.0,
            most as f64 / 1000.0,
        );
    }
}

/// a lit pipeline's lighting shape, as it compiles (diagnostics).
fn log_lit(key: &PipelineKey) {
    if key.fragment[30] == 0 {
        return;
    }
    let [shape, inputs] = [key.fragment[30], key.fragment[31]];
    log::info!(
        target: "zakuro_gpu::pipelines",
        "lit pipeline: {} lights, tables {:07b} inputs {:o} abs {:07b}, config {}, half {} view {} bump {} shadow {} fresnel {}{} clamp {}, units {:03b}",
        (shape >> 1) & 0xF,
        (shape >> 5) & 0x7F,
        inputs,
        (shape >> 12) & 0x7F,
        (shape >> 19) & 0xF,
        (shape >> 23) & 1,
        (shape >> 24) & 1,
        (shape >> 25) & 3,
        (shape >> 27) & 1,
        (shape >> 28) & 1,
        (shape >> 29) & 1,
        (shape >> 30) & 1,
        key.fragment[25] & 7,
    );
}

/// a draw pipeline for a key, with its vertex and fragment shader modules,
/// drawing depth in the depth format given.
#[allow(clippy::too_many_arguments)]
fn compile_pipeline(
    device: &ash::Device,
    cache: vk::PipelineCache,
    layout: vk::PipelineLayout,
    modules: [vk::ShaderModule; 2],
    tess_shaders: Option<[vk::ShaderModule; 2]>,
    key: &PipelineKey,
    flags: vk::PipelineCreateFlags,
    dynamic: Dynamic,
    depth_format: vk::Format,
) -> Result<vk::Pipeline, String> {
    make_pipeline(device, cache, layout, modules, tess_shaders, key, flags, dynamic, depth_format, None)
}

/// a pipeline for a key as compile_pipeline makes it, or one part of it
/// alone, a pipeline library, when part says which.
#[allow(clippy::too_many_arguments)]
fn make_pipeline(
    device: &ash::Device,
    cache: vk::PipelineCache,
    layout: vk::PipelineLayout,
    [vertex, fragment]: [vk::ShaderModule; 2],
    tess_shaders: Option<[vk::ShaderModule; 2]>,
    key: &PipelineKey,
    flags: vk::PipelineCreateFlags,
    dynamic: Dynamic,
    depth_format: vk::Format,
    part: Option<vk::GraphicsPipelineLibraryFlagsEXT>,
) -> Result<vk::Pipeline, String> {
    let entries: Vec<vk::SpecializationMapEntry> = (0..FRAGMENT_CONSTANTS as u32)
        .map(|id| vk::SpecializationMapEntry::default().constant_id(id).offset(id * 4).size(4))
        .collect();
    let constants: Vec<u8> = key.fragment.iter().flat_map(|value| value.to_le_bytes()).collect();
    let specialization = vk::SpecializationInfo::default().map_entries(&entries).data(&constants);
    let mut all_stages: Vec<vk::PipelineShaderStageCreateInfo<'_>> = Vec::with_capacity(4);
    all_stages.push(
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(vertex)
            .name(c"main"),
    );
    let pre_rast_count = if key.tess {
        let Some([tcs, tes]) = tess_shaders else {
            return Err("tessellation shaders not available on this device".to_owned());
        };
        all_stages.push(
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::TESSELLATION_CONTROL)
                .module(tcs)
                .name(c"main"),
        );
        all_stages.push(
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::TESSELLATION_EVALUATION)
                .module(tes)
                .name(c"main"),
        );
        3usize
    } else {
        1usize
    };
    all_stages.push(
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(fragment)
            .name(c"main")
            .specialization_info(&specialization),
    );
    // a library has the stage of its part, if any
    let stages = match part {
        None => &all_stages[..],
        Some(part) if part == vk::GraphicsPipelineLibraryFlagsEXT::PRE_RASTERIZATION_SHADERS => &all_stages[..pre_rast_count],
        Some(part) if part == vk::GraphicsPipelineLibraryFlagsEXT::FRAGMENT_SHADER => &all_stages[pre_rast_count..],
        Some(_) => &[],
    };
    let bindings = [vk::VertexInputBindingDescription::default()
        .binding(0)
        .stride(VERTEX_SIZE as u32)
        .input_rate(vk::VertexInputRate::VERTEX)];
    let attributes: Vec<_> = (0..6)
        .map(|location| {
            vk::VertexInputAttributeDescription::default()
                .location(location)
                .binding(0)
                .format(vk::Format::R32G32B32A32_SFLOAT)
                .offset(location * 16)
        })
        .collect();
    // the shaded pipelines read their vertices out of a storage buffer
    let vertex_input = match key.vertex {
        VertexStage::Placed => vk::PipelineVertexInputStateCreateInfo::default()
            .vertex_binding_descriptions(&bindings)
            .vertex_attribute_descriptions(&attributes),
        _ => vk::PipelineVertexInputStateCreateInfo::default(),
    };
    let topology = if key.tess {
        vk::PrimitiveTopology::PATCH_LIST
    } else {
        vk::PrimitiveTopology::TRIANGLE_LIST
    };
    let assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(topology);
    let tessellation_state = vk::PipelineTessellationStateCreateInfo::default().patch_control_points(3);
    let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
    // depth comes from the fragment shader, what the CPU sends it has
    // been clipped already, what the GPU shades has z clipped to 0..w.
    // the images run bottom up, so a triangle wound counter-clockwise
    // with y up is wound clockwise to Vulkan, which culls per draw
    let rasterization = vk::PipelineRasterizationStateCreateInfo::default()
        .depth_clamp_enable(dynamic.depth_clamp && key.vertex == VertexStage::Placed)
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .front_face(vk::FrontFace::CLOCKWISE)
        .line_width(1.0);
    let multisample =
        vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let depth_stencil = vk::PipelineDepthStencilStateCreateInfo::default();
    let mut attachment = vk::PipelineColorBlendAttachmentState::default()
        .color_write_mask(vk::ColorComponentFlags::from_raw(key.mask));
    if let Some(config) = key.blend {
        let equation = blend_equation(config);
        attachment = attachment
            .blend_enable(true)
            .color_blend_op(equation.color_blend_op)
            .alpha_blend_op(equation.alpha_blend_op)
            .src_color_blend_factor(equation.src_color_blend_factor)
            .dst_color_blend_factor(equation.dst_color_blend_factor)
            .src_alpha_blend_factor(equation.src_alpha_blend_factor)
            .dst_alpha_blend_factor(equation.dst_alpha_blend_factor);
    }
    let attachments = [attachment];
    let mut blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&attachments);
    if let Some(op) = key.logic_op {
        blend = blend.logic_op_enable(true).logic_op(logic_op(op));
    }
    let mut dynamic_states = vec![
        vk::DynamicState::VIEWPORT,
        vk::DynamicState::SCISSOR,
        vk::DynamicState::DEPTH_TEST_ENABLE,
        vk::DynamicState::DEPTH_WRITE_ENABLE,
        vk::DynamicState::DEPTH_COMPARE_OP,
        vk::DynamicState::STENCIL_TEST_ENABLE,
        vk::DynamicState::STENCIL_OP,
        vk::DynamicState::STENCIL_COMPARE_MASK,
        vk::DynamicState::STENCIL_WRITE_MASK,
        vk::DynamicState::STENCIL_REFERENCE,
        vk::DynamicState::BLEND_CONSTANTS,
        vk::DynamicState::CULL_MODE,
    ];
    if dynamic.blend {
        dynamic_states.extend([
            vk::DynamicState::COLOR_BLEND_ENABLE_EXT,
            vk::DynamicState::COLOR_BLEND_EQUATION_EXT,
            vk::DynamicState::COLOR_WRITE_MASK_EXT,
        ]);
    }
    if dynamic.logic_op {
        dynamic_states.extend([vk::DynamicState::LOGIC_OP_ENABLE_EXT, vk::DynamicState::LOGIC_OP_EXT]);
    }
    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
    let color_formats = [COLOR_FORMAT];
    let depth_format = if key.depth { depth_format } else { vk::Format::UNDEFINED };
    let mut rendering = vk::PipelineRenderingCreateInfo::default()
        .color_attachment_formats(&color_formats)
        .depth_attachment_format(depth_format)
        .stencil_attachment_format(depth_format);
    let mut library = vk::GraphicsPipelineLibraryCreateInfoEXT::default().flags(part.unwrap_or_default());
    let mut info = vk::GraphicsPipelineCreateInfo::default()
        .flags(if part.is_some() { flags | vk::PipelineCreateFlags::LIBRARY_KHR } else { flags })
        .stages(stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&assembly)
        .viewport_state(&viewport)
        .rasterization_state(&rasterization)
        .multisample_state(&multisample)
        .depth_stencil_state(&depth_stencil)
        .color_blend_state(&blend)
        .dynamic_state(&dynamic)
        .layout(layout)
        .push_next(&mut rendering);
    if key.tess && (part.is_none() || part == Some(vk::GraphicsPipelineLibraryFlagsEXT::PRE_RASTERIZATION_SHADERS)) {
        info = info.tessellation_state(&tessellation_state);
    }
    if part.is_some() {
        info = info.push_next(&mut library);
    }
    // SAFETY: every state the create info points at lives until it
    // returns
    unsafe { device.create_graphics_pipelines(cache, &[info], None) }
        .map(|pipelines| pipelines[0])
        .map_err(|(_, error)| format!("could not create a pipeline, {error}"))
}

/// a pipeline made of four libraries, VK_EXT_graphics_pipeline_library,
/// each kept: the vertex input, the vertex stage, the fragment stage and
/// the blending. the driver compiles a vertex and a fragment shader
/// together for a pipeline made whole, seconds for these on the console's
/// CPU and again for each pairing of the two; made apart, each is compiled
/// once, and a pairing is a link of them, a fraction of a millisecond.
#[derive(Default)]
pub(crate) struct Libraries {
    /// the parts made, and those a thread is making.
    parts: Mutex<(HashMap<Part, vk::Pipeline>, HashSet<Part>)>,
    made: Condvar,
}

/// a part of a pipeline, by what decides it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Part {
    /// whether the vertices come placed, from a vertex buffer, and whether tessellation uses `PATCH_LIST`.
    Input(bool, bool),
    /// the vertex shader, whether its vertices come placed (depth clamp), and whether tessellation is attached.
    Vertex(vk::ShaderModule, bool, bool),
    /// the fragment shader, its constants, and whether there is depth.
    Fragment(vk::ShaderModule, [u32; FRAGMENT_CONSTANTS], bool),
    /// blending, the logic op, the write mask, and whether there is depth.
    Output(Option<u32>, Option<LogicOp>, u32, bool),
}

impl Part {
    fn flag(&self) -> vk::GraphicsPipelineLibraryFlagsEXT {
        match self {
            Part::Input(..) => vk::GraphicsPipelineLibraryFlagsEXT::VERTEX_INPUT_INTERFACE,
            Part::Vertex(..) => vk::GraphicsPipelineLibraryFlagsEXT::PRE_RASTERIZATION_SHADERS,
            Part::Fragment(..) => vk::GraphicsPipelineLibraryFlagsEXT::FRAGMENT_SHADER,
            Part::Output(..) => vk::GraphicsPipelineLibraryFlagsEXT::FRAGMENT_OUTPUT_INTERFACE,
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Part::Input(..) => "vertex input",
            Part::Vertex(..) => "vertex stage",
            Part::Fragment(..) => "fragment stage",
            Part::Output(..) => "blending",
        }
    }

    /// the four parts of the pipeline for a key.
    fn of(key: &PipelineKey, [vertex, fragment]: [vk::ShaderModule; 2], dynamic: Dynamic) -> [Part; 4] {
        let placed = key.vertex == VertexStage::Placed;
        // state the draws set as they go is left out, sharing the part
        let (blend, mask) = if dynamic.blend { (None, 0xF) } else { (key.blend, key.mask) };
        let logic_op = if dynamic.logic_op { None } else { key.logic_op };
        [
            Part::Input(placed, key.tess),
            Part::Vertex(vertex, placed, key.tess),
            Part::Fragment(fragment, key.fragment, key.depth),
            Part::Output(blend, logic_op, mask, key.depth),
        ]
    }
}

impl Libraries {
    /// a part, made unless a thread made it before. one making it now is
    /// waited for when wait, else it is an error.
    fn part(
        &self,
        part: Part,
        wait: bool,
        make: impl FnOnce() -> Result<vk::Pipeline, String>,
    ) -> Result<vk::Pipeline, String> {
        let lock = || self.parts.lock().unwrap_or_else(PoisonError::into_inner);
        let mut parts = lock();
        loop {
            if let Some(&library) = parts.0.get(&part) {
                return Ok(library);
            }
            if !wait {
                return Err("part not made yet".to_owned());
            }
            if !parts.1.contains(&part) {
                break;
            }
            parts = self.made.wait(parts).unwrap_or_else(PoisonError::into_inner);
        }
        struct InProgress<'a> {
            libraries: &'a Libraries,
            part: Part,
            done: bool,
        }
        impl Drop for InProgress<'_> {
            fn drop(&mut self) {
                if !self.done {
                    let mut parts = self.libraries.parts.lock().unwrap_or_else(PoisonError::into_inner);
                    parts.1.remove(&self.part);
                    self.libraries.made.notify_all();
                }
            }
        }
        parts.1.insert(part);
        drop(parts);
        let mut guard = InProgress { libraries: self, part, done: false };
        let made = make();
        let mut parts = lock();
        parts.1.remove(&part);
        if let Ok(library) = made {
            parts.0.insert(part, library);
        }
        guard.done = true;
        self.made.notify_all();
        made
    }

    /// destroys every part, once no pipeline linked from them is left.
    ///
    /// SAFETY: the caller destroyed those.
    unsafe fn destroy(&self, device: &ash::Device) {
        let mut parts = self.parts.lock().unwrap_or_else(PoisonError::into_inner);
        for (_, library) in parts.0.drain() {
            device.destroy_pipeline(library, None);
        }
    }
}

/// a pipeline for a key: the whole one the cache on disk kept from before
/// when it has it, else linked from the libraries, making those it lacks,
/// or with no libraries compiled whole. with FAIL_ON_PIPELINE_COMPILE_REQUIRED
/// in flags, nothing that needs compiling is made, which is an error.
#[allow(clippy::too_many_arguments)]
fn build_pipeline(
    device: &ash::Device,
    cache: vk::PipelineCache,
    layout: vk::PipelineLayout,
    modules: [vk::ShaderModule; 2],
    tess_shaders: Option<[vk::ShaderModule; 2]>,
    key: &PipelineKey,
    flags: vk::PipelineCreateFlags,
    dynamic: Dynamic,
    depth_format: vk::Format,
    libraries: Option<&Libraries>,
) -> Result<vk::Pipeline, String> {
    let Some(libraries) = libraries else {
        return compile_pipeline(device, cache, layout, modules, tess_shaders, key, flags, dynamic, depth_format);
    };
    let fail = vk::PipelineCreateFlags::FAIL_ON_PIPELINE_COMPILE_REQUIRED;
    let only_kept = flags.contains(fail);
    let mut made = [vk::Pipeline::null(); 4];
    for (made, part) in made.iter_mut().zip(Part::of(key, modules, dynamic)) {
        *made = libraries.part(part, !only_kept, || {
            if only_kept {
                return Err("part not made yet".to_owned());
            }
            let started = std::time::Instant::now();
            let library = make_pipeline(device, cache, layout, modules, tess_shaders, key, flags, dynamic, depth_format, Some(part.flag()));
            let took = started.elapsed();
            if library.is_ok() && took.as_millis() > 250 {
                log::info!(target: "zakuro_gpu::pipelines", "slow library: {} ms for the {}", took.as_millis(), part.name());
            }
            library
        })?;
    }
    let mut linked = vk::PipelineLibraryCreateInfoKHR::default().libraries(&made);
    let info = vk::GraphicsPipelineCreateInfo::default().flags(flags & !fail).layout(layout).push_next(&mut linked);
    // SAFETY: the libraries live until every pipeline is destroyed
    unsafe { device.create_graphics_pipelines(cache, &[info], None) }
        .map(|pipelines| pipelines[0])
        .map_err(|(_, error)| format!("could not link a pipeline, {error}"))
}

pub struct Hardware {
    /// the device, maybe the presenter's too, kept until this lets go.
    _shared: Arc<SharedDevice>,
    /// whether the presenter shares the device, and shows screens straight
    /// from the images the GPU turns them upright into.
    direct: bool,
    device: ash::Device,
    push: DescriptorPusher,
    dynamic_rendering: Option<ash::khr::dynamic_rendering::Device>,
    sync2: Option<ash::khr::synchronization2::Device>,
    extended_dynamic_state: Option<ash::ext::extended_dynamic_state::Device>,
    cache_control: bool,
    /// Consecutive/accumulated slow (`>= 2 ms`) `FAIL_ON_PIPELINE_COMPILE_REQUIRED` misses
    /// on drivers without pipeline libraries; trips a circuit breaker after 2 slow misses so
    /// stock mobile drivers (e.g. Adreno) stop stalling the render thread for 12–18 ms per miss.
    slow_cache_misses: u8,
    queue: vk::Queue,
    /// see SharedDevice::queue_lock.
    queue_lock: Arc<std::sync::Mutex<()>>,
    memory_types: vk::PhysicalDeviceMemoryProperties,
    uniform_alignment: u64,
    storage_alignment: u64,
    pool: vk::CommandPool,
    commands: vk::CommandBuffer,
    fence: vk::Fence,
    /// the batches handed to the GPU that it may still be running, oldest
    /// first.
    in_flight: VecDeque<Frame>,
    /// command buffers, fences and rings free for the next batch.
    free: Vec<Frame>,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    vertex_shader: vk::ShaderModule,
    fragment_shader: vk::ShaderModule,
    depth_fragment_shader: vk::ShaderModule,
    shade_shader: vk::ShaderModule,
    tess_shaders: Option<[vk::ShaderModule; 2]>,
    /// whether draws go to shade_shader.
    shades: bool,
    /// whether programs are translated rather than interpreted.
    translates: bool,
    /// what a surface's memory was read into last, the next read's buffer.
    scratch: Vec<u8>,
    /// the programs seen and how far their translation got.
    translated: QuickMap<ProgramKey, Translation>,
    /// a program's key by its fingerprint to the one by the code it can
    /// reach, which translated goes by.
    reached: QuickMap<ProgramKey, ProgramKey>,
    /// the last draw's program and how far its translation got, which the
    /// next draw mostly shares, until the compiler brings anything in.
    last_translation: Option<(ProgramKey, Translation)>,
    /// the same for the last geometry draw.
    last_geometry: Option<(ProgramKey, Translation)>,
    /// the draws with a geometry shader drawn here rather than on the CPU.
    pub(super) geometry_draws: u64,
    /// the pipelines draws stood in for with the generic one, since when,
    /// and whether that went on long enough to be told (diagnostics).
    stand_ins: std::collections::HashMap<PipelineKey, (std::time::Instant, bool)>,
    /// the modules made, by their source, which programs differing only in
    /// words they never run share, and so their pipelines.
    modules: HashMap<String, vk::ShaderModule>,
    /// a translated module's program, which a pipeline using it is kept
    /// by.
    program_of: HashMap<vk::ShaderModule, ProgramKey>,
    /// whether draws wait for their translations and pipelines rather than
    /// draw the same through others meanwhile.
    waits: bool,
    /// whether draws always go through the generic fragment shader, to
    /// compare the two.
    generic: bool,
    compiler: Compiler,
    /// whether the device does logic ops.
    logic_ops: bool,
    /// whether a viewport's depth range may go past 0..1, see render_device.
    unrestricted_depth: bool,
    /// the state draws set as they go, and what sets it.
    dynamic: Dynamic,
    blend_state: Option<ash::ext::extended_dynamic_state3::Device>,
    logic_op_state: Option<ash::ext::extended_dynamic_state2::Device>,
    /// where the batch copied programs, by their fingerprints.
    programs: QuickMap<u64, u64>,
    /// the blocks the last draw staged, its uniforms and what else its
    /// vertex shader read.
    uniforms: UniformBlock,
    shading: Block,
    pipelines: QuickMap<PipelineKey, vk::Pipeline>,
    /// the last pipeline a draw found made for its own key, which the next
    /// draw mostly shares. a pipeline stays in the map for good.
    last_pipeline: Option<(PipelineKey, vk::Pipeline)>,
    /// made the first time a display transfer runs here.
    transfer: Option<Compute>,
    /// made the first time a texture is read out of a depth buffer, with
    /// where the samples go on the way.
    depth: Option<Compute>,
    /// made the first time a scaled depth buffer is read back on a GPU that
    /// cannot blit depth formats (e.g. stock Adreno), downscaling directly into
    /// the 1x readback buffer on the GPU.
    depth_downscale: Option<Compute>,
    /// made the first time a scaled screen is captured.
    upright: Option<Compute>,
    /// the same writing an image, made the first time it is needed.
    upright_image: Option<Compute>,
    /// 3D-only Post-FX compute pipelines & reusable offscreen HDR/AO/DoF targets.
    post_fx: post_fx_vk::PostFxRuntime,
    samples: Option<Local>,
    samplers: QuickMap<(u8, Wrap, Wrap, u32, i16, u8), vk::Sampler>,
    default_sampler: vk::Sampler,
    anisotropy: u8,
    max_anisotropy: f32,
    skip_screen_sync: bool,
    ring: Buffer,
    used: u64,
    ring_target_size: u64,
    readback: Option<Buffer>,
    surfaces: Vec<Surface>,
    /// by the address of the decoded texels.
    textures: QuickMap<usize, Texture>,
    /// textures copied from surfaces, by what they are and the scale copied at.
    copies: QuickMap<(DrawnTexture, u32), Copied>,
    /// texture pack pictures, by the hash of the textures they replace.
    replaced: HashMap<u64, Replaced>,
    /// reverse lookup from `vk::ImageView` to replacement hash so `replay_between_ops`
    /// can refresh `replaced.used` in O(1) when replaying a cached frame tape.
    replaced_by_view: QuickMap<vk::ImageView, u64>,
    /// Device-local 64 MiB slab suballocator dedicated exclusively to HD
    /// replacement `vk::Image` allocations (eliminating NVIDIA's 4,096
    /// per-allocation cap and avoiding `bufferImageGranularity` hazards).
    replaced_slabs: SlabPool<vk::DeviceMemory>,
    /// Evicted HD replacement images waiting for the batch that last used them
    /// to finish executing on the GPU before destroying image/view and returning
    /// their slab allocation.
    retired_replaced: Vec<(u64, ReplacedImage)>,
    /// Live HD replacement bytes currently accounted in `self.replaced`.
    replaced_bytes: u64,
    /// Static upper-bound VRAM budget for HD replacements (computed from device
    /// local heap size & GPU class, or overridden in tests).
    replaced_budget: u64,
    /// Largest `DEVICE_LOCAL` heap size in bytes (used for OOM budget floor).
    local_vram: u64,
    /// Index of the largest `DEVICE_LOCAL` memory heap (for `VK_EXT_memory_budget`).
    device_local_heap: Option<usize>,
    /// Whether the physical device exposes `VK_EXT_memory_budget`.
    has_memory_budget: bool,
    /// Most recently queried dynamic VRAM budget from `VK_EXT_memory_budget`
    /// (clamped to `replaced_budget`), refreshed periodically and before eviction.
    dynamic_replaced_budget: u64,
    /// Temporary lower budget ceiling applied after a GPU OOM error; relaxes
    /// gradually once batches succeed without further OOMs.
    replaced_oom_cap: Option<u64>,
    /// Batch at which the last OOM (or last OOM cap recovery step) occurred.
    replaced_last_oom_batch: u64,
    /// Hard upper bound on total `VkDeviceMemory` allocations (slabs + oversized
    /// dedicated images) owned by `replaced_slabs` — replaces the old artificial
    /// per-texture `replaced_most` count cap.
    replaced_max_allocs: usize,
    /// how long the batch being recorded spent uploading them, and how many
    /// bytes it uploaded.
    replacing: (std::time::Duration, u64),
    /// Reusable host-visible staging buffers for >`RING_PICTURE` HD texture
    /// uploads: `(last_used_batch, buffer)`. Reused once `last_used_batch`
    /// completes; freed when idle for `REPLACED_IDLE` batches, on OOM, or on
    /// `clear_replaced`.
    picture_staging: Vec<(u64, Buffer)>,
    /// One-shot staging buffers (depth uploads or overflow >`RING_PICTURE`
    /// uploads), by batch, freed once it is done.
    staged: Vec<(u64, Buffer)>,
    /// pictures asked for and not uploaded yet, by hash, with the batch
    /// they were last asked for in.
    waiting: HashMap<u64, (Arc<Material>, u64)>,
    /// the batch pictures are read and uploaded again from, after the GPU
    /// had no memory for one.
    replacing_from: u64,
    /// the widest or highest image the GPU makes.
    max_image_size: u32,
    /// what unused texture units sample.
    blank: Image,
    /// the tables' generation and where the batch copied them.
    tables: Option<((u64, u64, u64), u64)>,
    recording: bool,
    /// uploads waiting for a barrier before anything reads them.
    uploads: bool,
    /// the color and depth surfaces being rendered into.
    rendering: Option<(usize, Option<usize>)>,
    /// what the draws do for frame interpolation.
    pub(crate) pass: Pass,
    /// whether draws go into twins at all, which frame interpolation turns
    /// on for a title drawing a picture every other refresh.
    twins: bool,
    /// draws waiting to go into twins, after the rendering they follow ends,
    /// so that each run of draws into the same buffers renders into their
    /// twins once rather than once a draw.
    twin_draws: Vec<Recorded>,
    /// textures copied from twins, as copies has those from surfaces.
    twin_copies: QuickMap<(DrawnTexture, u32), Copied>,
    /// the batch the draw a draw in between follows staged its vertices
    /// and its indices in, and where, which the one in between reads too.
    twinned_inputs: Option<(u64, Staged, Staged)>,
    /// arbitrary-t (> 60 FPS) replay interpolation mode: records a triple-buffered
    /// twin tape during emulation and replays it on demand at any `t` on present.
    replay_mode: bool,
    /// pending sparse uniform delta for the current draw in `replay_mode`.
    pub(crate) pending_delta: Option<crate::interpolation::UniformDelta>,
    /// metadata of a just-recorded moving `Geometry::Placed` draw awaiting its
    /// `t = 0.0` vertex capture.
    replay_placed_pending: Option<ReplayPlacedPending>,
    /// transient pre-clip `now` vertices/triangles stashed when a `Direct` draw
    /// might need to upgrade to `Clipped` if `before` has `clip.w < 1e-5`.
    replay_placed_now_shaded: Vec<super::Vertex>,
    replay_placed_now_tris: Vec<u32>,
    /// scratch buffers reused during `PlacedLerp::Clipped` replay.
    replay_clip_verts: Vec<super::Vertex>,
    replay_clip_placed: Vec<Screen>,
    replay_clip_slots: Vec<u32>,
    replay_clip_indices: Vec<u32>,
    /// triple-buffered frame tapes (one active for replay, one building, one retiring)
    /// so `commit_replay_frame()` never stalls waiting on a just-replayed slot.
    replay_slots: [ReplaySlot; REPLAY_SLOTS],
    replay_build: usize,
    replay_active: Option<usize>,
    replay_batch: Option<u64>,
    /// monotonic counter incremented at the start of each `replay_between_ops`
    /// so mid-replay `RING_FLUSH` submits never invalidate an earlier stereo eye's
    /// `twin_upright` image.
    replay_gen: u64,
    replaying: bool,
    batch: u64,
    name: String,
    /// how many times the console's resolution surfaces are drawn at.
    scale: u32,
    /// what depth buffers are drawn into, DEPTH_FORMAT, or where the GPU
    /// can't, FLOAT_DEPTH_FORMAT.
    depth_format: vk::Format,
    /// whether the GPU can blit the color format, which scaling needs.
    blits: bool,
    /// whether it can blit the depth format too. Intel's drivers for
    /// Windows can't blit into it, so there a depth buffer is scaled on the
    /// CPU on its way to and from memory, which is rare, and it has no image
    /// at the console's resolution.
    depth_blits: bool,
    /// whether depth surfaces may carry `VK_IMAGE_USAGE_SAMPLED_BIT` for GPU compute downscaling.
    depth_samples: bool,
    /// whether the depth format supports `SAMPLED_IMAGE` for 3D Post-FX (GTAO / 3D shadows / DoF).
    depth_post_fx_sampled: bool,
    #[cfg(test)]
    pub(super) mixed_twin_scale: bool,
    timing: Option<Timing>,
    barriers: u64,
    /// whether anything that writes memory was recorded since the last
    /// barrier, without which another one adds nothing.
    unfenced: bool,
    renderings: u64,
    draws: u64,
    /// the kind of the draw being recorded, for ZAKURO_GPU_DRAW_TIMES:
    /// bit 0 lighting, 1 depth from the shader, 2-4 texture units, 5 the
    /// procedural texture, 6 the alpha test, 7 blending, 8-15 the target's
    /// width / 8, 16-23 its height / 8
    draw_class: u32,
    /// the dynamic state and graphics pipeline the last draw in this command
    /// buffer left set, which the next one skips setting again when it is
    /// the same, none after anything that could have changed them.
    last_draw_state: Option<(vk::Pipeline, DrawState)>,
    /// the graphics descriptors currently pushed/bound on `self.commands`.
    pushed_descriptors: [Option<PushedBinding>; GRAPHICS_BINDINGS],
    /// the index buffer currently bound at offset 0 (`UINT32`) on `self.commands`.
    bound_index_buffer: Option<vk::Buffer>,
    /// cached `(key, resolved_height, color_idx, depth_idx)` for the last draw
    /// target lookup, cleared whenever `self.surfaces` changes length/order.
    last_target: Option<(TargetKey, u32, usize, Option<usize>)>,
    /// incremented whenever any surface's `checked` flag is set to `true`.
    checked_epoch: u64,
    /// the vertices of a draw as made, before they go to the staging buffer.
    vertex_scratch: Vec<[f32; 24]>,
    /// the texture units whose coordinate v the next placed vertices flip, for
    /// draws sampling the target they draw into directly.
    flip_v: u8,
    /// the pipelines compiled before, kept on disk between runs, so a
    /// combination of fragment stages seen once does not stall again.
    pipeline_cache: vk::PipelineCache,
    /// the parts pipelines are linked from, when the device does that.
    libraries: Option<Arc<Libraries>>,
    /// the file they are kept in, none for nowhere.
    kept_pipelines: Option<Arc<std::path::Path>>,
    /// whether the pipeline cache needs saving on drop (legacy migration or
    /// missing cache file or synchronous compilation on the main thread).
    pipeline_cache_dirty: bool,
    /// the keys of the pipelines the title used, kept beside them so the
    /// next run makes them all while it starts rather than as it plays.
    known_keys: std::collections::HashSet<PipelineKey>,
}

impl Hardware {
    /// on a device of its own, keeping no pipelines, as the tests draw.
    #[cfg(test)]
    pub fn new() -> Result<Hardware, String> {
        Hardware::with_device(Arc::new(own_device()?), false, None)
    }

    /// draws with a device made by render_device, which the presenter may
    /// share, and then shows screens straight from the GPU when direct. the
    /// pipelines it compiles are kept in the file given.
    pub fn with_device(shared: Arc<SharedDevice>, direct: bool, kept_pipelines: Option<std::path::PathBuf>) -> Result<Hardware, String> {
        let kept_pipelines: Option<Arc<std::path::Path>> = kept_pipelines.map(Into::into);
        let (instance, device, physical, family) = (shared.instance.clone(), shared.device.clone(), shared.physical, shared.family);
        let (logic_ops, statistics, dynamic) = (shared.logic_ops, shared.statistics, shared.dynamic);
        let unrestricted_depth = shared.unrestricted_depth;
        let max_anisotropy = shared.max_anisotropy;
        // SAFETY: the physical device came from this instance
        let properties = unsafe { instance.get_physical_device_properties(physical) };
        let name = properties.device_name_as_c_str().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let push = if shared.use_push_descriptor {
            DescriptorPusher::Push(ash::khr::push_descriptor::Device::new(&instance, &device))
        } else {
            DescriptorPusher::Pool(PoolAllocator::default())
        };
        let dynamic_rendering = shared
            .use_khr_dynamic_rendering
            .then(|| ash::khr::dynamic_rendering::Device::new(&instance, &device));
        let sync2 = shared
            .use_khr_synchronization2
            .then(|| ash::khr::synchronization2::Device::new(&instance, &device));
        let extended_dynamic_state = shared
            .use_ext_extended_dynamic_state
            .then(|| ash::ext::extended_dynamic_state::Device::new(&instance, &device));
        let cache_control = shared.cache_control;

        // SAFETY: everything below is made from the device just created,
        // with create infos that live as long as each call
        unsafe {
            let queue = shared.queue;
            let queue_lock = shared.queue_lock.clone();
            let memory_types = instance.get_physical_device_memory_properties(physical);
            let pool = device
                .create_command_pool(
                    &vk::CommandPoolCreateInfo::default()
                        .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER)
                        .queue_family_index(family),
                    None,
                )
                .map_err(vk_error("create a command pool"))?;
            let buffers = device
                .allocate_command_buffers(
                    &vk::CommandBufferAllocateInfo::default()
                        .command_pool(pool)
                        .level(vk::CommandBufferLevel::PRIMARY)
                        .command_buffer_count(IN_FLIGHT as u32 + 1),
                )
                .map_err(vk_error("allocate a command buffer"))?;
            let fence = device.create_fence(&vk::FenceCreateInfo::default(), None).map_err(vk_error("create a fence"))?;
            let mut spares = Vec::with_capacity(IN_FLIGHT);
            for &commands in &buffers[1..] {
                let fence = device.create_fence(&vk::FenceCreateInfo::default(), None).map_err(vk_error("create a fence"))?;
                spares.push((commands, fence));
            }

            // the fragment stages', then the program, what else it reads and
            // the inputs of the vertex shader
            // 8, what 6 holds again as a uniform buffer, which translated
            // programs read: Maxwell reads uniform buffers through its
            // constant cache, storage buffers a global load at a time
            let tessellation_shader = shared.tessellation_shader;
            let bindings: Vec<_> = (0..GRAPHICS_BINDINGS as u32)
                .map(|binding| {
                    vk::DescriptorSetLayoutBinding::default()
                        .binding(binding)
                        .descriptor_type(match binding {
                            0..=2 | 9..=11 => vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
                            3 | 8 => vk::DescriptorType::UNIFORM_BUFFER,
                            _ => vk::DescriptorType::STORAGE_BUFFER,
                        })
                        .descriptor_count(1)
                        .stage_flags(if binding == 3 && tessellation_shader {
                            vk::ShaderStageFlags::FRAGMENT
                                | vk::ShaderStageFlags::TESSELLATION_CONTROL
                                | vk::ShaderStageFlags::TESSELLATION_EVALUATION
                        } else if binding < 5 || binding >= 9 {
                            vk::ShaderStageFlags::FRAGMENT
                        } else {
                            vk::ShaderStageFlags::VERTEX
                        })
                })
                .collect();
            let set_layout_flags = if push.is_push() {
                vk::DescriptorSetLayoutCreateFlags::PUSH_DESCRIPTOR_KHR
            } else {
                vk::DescriptorSetLayoutCreateFlags::empty()
            };
            let set_layout = device
                .create_descriptor_set_layout(
                    &vk::DescriptorSetLayoutCreateInfo::default()
                        .flags(set_layout_flags)
                        .bindings(&bindings),
                    None,
                )
                .map_err(vk_error("create a descriptor set layout"))?;
            let set_layouts = [set_layout];
            let layout = device
                .create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&set_layouts), None)
                .map_err(vk_error("create a pipeline layout"))?;
            let module = |spirv: &[u8]| -> Result<vk::ShaderModule, String> {
                let words = ash::util::read_spv(&mut Cursor::new(spirv)).map_err(|e| e.to_string())?;
                device
                    .create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None)
                    .map_err(vk_error("create a shader module"))
            };
            let vertex_shader = module(if dynamic.depth_clamp { VERTEX_SPIRV } else { PORTABLE_VERTEX_SPIRV })?;
            let fragment_shader = module(FRAGMENT_SPIRV)?;
            let depth_fragment_shader = module(FRAGMENT_DEPTH_SPIRV)?;
            let shade_shader = module(SHADE_SPIRV)?;
            let tess_shaders = if tessellation_shader {
                Some([module(TESS_CTRL_SPIRV)?, module(TESS_EVAL_SPIRV)?])
            } else {
                None
            };

            let unmade = || Buffer {
                buffer: vk::Buffer::null(),
                memory: vk::DeviceMemory::null(),
                size: 0,
                mapped: std::ptr::null_mut(),
                incoherent: false,
            };
            let depth_format = depth_format(&instance, physical).ok_or("the GPU can't draw into a depth and stencil format")?;
            if depth_format == FLOAT_DEPTH_FORMAT {
                log::info!("depth buffers are drawn in 32-bit floats standing for the console's 24 bits");
            }
            let blits_into = |format| {
                let features = instance.get_physical_device_format_properties(physical, format).optimal_tiling_features;
                features.contains(vk::FormatFeatureFlags::BLIT_SRC | vk::FormatFeatureFlags::BLIT_DST)
            };
            let blits = blits_into(COLOR_FORMAT);
            // ZAKURO_DEPTH_BLITS=0 scales depth buffers the other way all the
            // same, to tell the two apart
            let depth_blits = blits_into(depth_format) && std::env::var("ZAKURO_DEPTH_BLITS").map_or(true, |v| v != "0");
            let depth_features = instance.get_physical_device_format_properties(physical, depth_format).optimal_tiling_features;
            let depth_post_fx_sampled = depth_features.contains(vk::FormatFeatureFlags::SAMPLED_IMAGE);
            let depth_samples = !depth_blits
                && depth_post_fx_sampled
                && std::env::var("ZAKURO_DEPTH_DOWNSCALE").map_or(true, |v| v != "0");
            if !depth_blits {
                if depth_samples {
                    log::info!("the GPU can't blit depth buffers; readbacks use GPU compute downscaling and uploads scale on the CPU");
                } else {
                    log::info!("the GPU can't blit depth buffers; they are scaled on the CPU on their way to and from memory");
                }
            }
            let timestamps = instance.get_physical_device_queue_family_properties(physical)[family as usize].timestamp_valid_bits > 0;
            let shades = match (std::env::var_os("ZAKURO_CPU_SHADERS"), std::env::var_os("ZAKURO_GPU_SHADERS")) {
                (Some(_), _) => false,
                (None, Some(_)) => true,
                // Discrete GPUs always shade vertices on the GPU. On Android, enable GPU vertex
                // shading automatically when the driver exposes dynamic blend or pipeline libraries
                // (e.g. Turnip on Adreno), avoiding monolithic pipeline explosions on stock drivers.
                (None, None) => {
                    properties.device_type != vk::PhysicalDeviceType::INTEGRATED_GPU
                        || (cfg!(target_os = "android") && (dynamic.blend || dynamic.libraries))
                }
            };
            let translates = std::env::var_os("ZAKURO_INTERPRET_SHADERS").is_none();
            let waits = cfg!(test) || std::env::var_os("ZAKURO_WAIT_FOR_SHADERS").is_some();
            let libraries = dynamic.libraries.then(|| Arc::new(Libraries::default()));
            let fragments = [fragment_shader, depth_fragment_shader];
            let cache_missing = kept_pipelines.as_deref().is_some_and(|p| !p.exists());
            // the driver checks the data is for this GPU and ignores it if not
            let (saved, migrated) = kept_pipelines.as_deref().and_then(read_pipeline_cache).unwrap_or_default();
            // On drivers without pipeline libraries, an empty on-disk pipeline cache cannot hit on
            // synchronous `FAIL_ON_PIPELINE_COMPILE_REQUIRED` lookups, yet stock mobile drivers
            // (Adreno) can still spend 12–18 ms per miss before failing. On macOS (MoltenVK),
            // `VkPipelineCache` only caches SPIR-V -> MSL and still runs synchronous Metal PSO
            // compilation (`newRenderPipelineStateWithDescriptor:`) for 35–95 ms per specialization
            // even when returning `VK_SUCCESS`, bypassing the background shader compiler threads.
            let cache_control = cache_control
                && !cfg!(target_os = "macos")
                && (libraries.is_some() || !saved.is_empty());
            let pipeline_cache_dirty = migrated || cache_missing;
            let t_cache = std::time::Instant::now();
            let pipeline_cache = device
                .create_pipeline_cache(&vk::PipelineCacheCreateInfo::default().initial_data(&saved), None)
                .or_else(|_| device.create_pipeline_cache(&vk::PipelineCacheCreateInfo::default(), None))
                .map_err(vk_error("create a pipeline cache"))?;
            log::info!("pipelines: vkCreatePipelineCache in {:.0} ms", t_cache.elapsed().as_secs_f64() * 1000.0);
            let compiler = Compiler::start(device.clone(), pipeline_cache, kept_pipelines.clone(), layout, fragments, tess_shaders, dynamic, depth_format, libraries.clone());
            let blend_state = dynamic.blend.then(|| ash::ext::extended_dynamic_state3::Device::new(&instance, &device));
            let logic_op_state = dynamic.logic_op.then(|| ash::ext::extended_dynamic_state2::Device::new(&instance, &device));
            let available_exts = instance.enumerate_device_extension_properties(physical).unwrap_or_default();
            let has_memory_budget = has_extension(&available_exts, ash::ext::memory_budget::NAME);
            let heaps = &memory_types.memory_heaps[..memory_types.memory_heap_count as usize];
            let device_local_heap = heaps
                .iter()
                .enumerate()
                .filter(|(_, heap)| heap.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL))
                .max_by_key(|(_, heap)| heap.size)
                .map(|(idx, _)| idx);
            let local_vram = device_local_heap.map_or(1 << 30, |idx| heaps[idx].size);
            let replaced_budget = {
                #[cfg(target_os = "android")]
                {
                    (local_vram / 4).min(768 << 20)
                }
                #[cfg(not(target_os = "android"))]
                match properties.device_type {
                    vk::PhysicalDeviceType::INTEGRATED_GPU => (local_vram / 2).min(3 << 30),
                    _ => (local_vram * 3 / 4).min(6 << 30),
                }
            };
            let dynamic_replaced_budget = query_vram_budget(
                &instance,
                physical,
                has_memory_budget,
                device_local_heap,
                0,
                replaced_budget,
            );
            log::info!(
                "HD texture slab streaming: local_vram={} MiB, budget={} MiB (VK_EXT_memory_budget={has_memory_budget}, effective={} MiB, slab={} MiB)",
                local_vram >> 20,
                replaced_budget >> 20,
                dynamic_replaced_budget >> 20,
                SLAB_SIZE >> 20,
            );
            let replaced_max_allocs = ((properties.limits.max_memory_allocation_count / 2).min(2048) as usize).max(16);
            let mut hardware = Hardware {
                ring: unmade(),
                in_flight: VecDeque::with_capacity(IN_FLIGHT),
                free: spares
                    .into_iter()
                    .map(|(commands, fence)| Frame {
                        commands,
                        fence,
                        ring: unmade(),
                        pending: None,
                        descriptor_pools: Vec::new(),
                    })
                    .collect(),
                blank: Image { image: vk::Image::null(), memory: vk::DeviceMemory::null(), view: vk::ImageView::null(), depth_views: None },
                _shared: shared,
                direct,
                device,
                push,
                dynamic_rendering,
                sync2,
                extended_dynamic_state,
                cache_control,
                slow_cache_misses: 0,
                queue,
                queue_lock,
                memory_types,
                uniform_alignment: properties.limits.min_uniform_buffer_offset_alignment.max(16),
                storage_alignment: properties.limits.min_storage_buffer_offset_alignment.max(16),
                pool,
                commands: buffers[0],
                fence,
                set_layout,
                layout,
                vertex_shader,
                fragment_shader,
                depth_fragment_shader,
                shade_shader,
                tess_shaders,
                shades,
                translates,
                scratch: Vec::new(),
                translated: QuickMap::default(),
                reached: QuickMap::default(),
                last_translation: None,
                last_geometry: None,
                geometry_draws: 0,
                stand_ins: Default::default(),
                modules: HashMap::new(),
                program_of: HashMap::new(),
                waits,
                generic: std::env::var_os("ZAKURO_GENERIC_SHADERS").is_some(),
                compiler,
                logic_ops,
                unrestricted_depth,
                dynamic,
                blend_state,
                logic_op_state,
                programs: QuickMap::default(),
                uniforms: UniformBlock::new(),
                shading: Block::default(),
                pipelines: QuickMap::default(),
                last_pipeline: None,
                transfer: None,
                depth: None,
                depth_downscale: None,
                upright: None,
                upright_image: None,
                post_fx: post_fx_vk::PostFxRuntime::default(),
                samples: None,
                samplers: QuickMap::default(),
                default_sampler: vk::Sampler::null(),
                anisotropy: 1,
                max_anisotropy,
                skip_screen_sync: false,
                used: 0,
                ring_target_size: RING_INITIAL,
                readback: None,
                surfaces: Vec::new(),
                textures: QuickMap::default(),
                copies: QuickMap::default(),
                replaced: HashMap::new(),
                replaced_by_view: QuickMap::default(),
                replaced_slabs: SlabPool::new(SLAB_SIZE),
                retired_replaced: Vec::new(),
                replaced_bytes: 0,
                replaced_budget,
                local_vram,
                device_local_heap,
                has_memory_budget,
                dynamic_replaced_budget,
                replaced_oom_cap: None,
                replaced_last_oom_batch: 0,
                replaced_max_allocs,
                replacing: (std::time::Duration::ZERO, 0),
                picture_staging: Vec::new(),
                staged: Vec::new(),
                waiting: HashMap::new(),
                replacing_from: 0,
                max_image_size: properties.limits.max_image_dimension2_d,
                tables: None,
                recording: false,
                uploads: false,
                rendering: None,
                pass: Pass::Real,
                twins: false,
                twin_draws: Vec::new(),
                twin_copies: QuickMap::default(),
                twinned_inputs: None,
                replay_mode: false,
                pending_delta: None,
                replay_placed_pending: None,
                replay_placed_now_shaded: Vec::new(),
                replay_placed_now_tris: Vec::new(),
                replay_clip_verts: Vec::new(),
                replay_clip_placed: Vec::new(),
                replay_clip_slots: Vec::new(),
                replay_clip_indices: Vec::new(),
                replay_slots: std::array::from_fn(|_| ReplaySlot::default()),
                replay_build: 0,
                replay_active: None,
                replay_batch: None,
                replay_gen: 0,
                replaying: false,
                batch: 0,
                name,
                scale: 1,
                depth_format,
                blits,
                depth_blits,
                depth_samples,
                depth_post_fx_sampled,
                #[cfg(test)]
                mixed_twin_scale: false,
                // the queue has to count time for timestamps to mean anything
                timing: (std::env::var_os("ZAKURO_GPU_TIMES").is_some() && timestamps).then(|| Timing {
                        period: properties.limits.timestamp_period as f64,
                        pools: HashMap::new(),
                        current: Work::Other,
                        per_draw: std::env::var_os("ZAKURO_GPU_DRAW_TIMES").is_some(),
                        current_class: u32::MAX,
                        by_class: HashMap::new(),
                        draw_counts: HashMap::new(),
                        class_fragments: HashMap::new(),
                        totals: [0.0; WORK_NAMES.len()],
                        batches: 0,
                        barriers: 0,
                        renderings: 0,
                        draws: 0,
                        // a query per draw counts the fragments then, and two
                        // of a kind cannot be active at once
                        statistics: (statistics && std::env::var_os("ZAKURO_GPU_DRAW_TIMES").is_none()).then(HashMap::new),
                        counts: [0; 4],
                        waited: [(0.0, 0); 2],
                        last_end: 0,
                        span_start: 0,
                        gaps: 0.0,
                        longest_gap: 0.0,
                    }),
                barriers: 0,
                unfenced: true,
                renderings: 0,
                draws: 0,
                draw_class: u32::MAX,
                last_draw_state: None,
                pushed_descriptors: [None; GRAPHICS_BINDINGS],
                bound_index_buffer: None,
                last_target: None,
                checked_epoch: 1,
                vertex_scratch: Vec::new(),
                flip_v: 0,
                pipeline_cache,
                libraries,
                kept_pipelines,
                pipeline_cache_dirty,
                known_keys: std::collections::HashSet::new(),
            };
            let usage = ring_usage();
            hardware.ring = hardware.buffer(RING_INITIAL, usage, false)?;
            for i in 0..hardware.free.len() {
                hardware.free[i].ring = hardware.buffer(RING_INITIAL, usage, false)?;
            }
            hardware.begin()?;
            hardware.blank = hardware.image(
                1,
                1,
                COLOR_FORMAT,
                vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
                vk::ImageAspectFlags::COLOR,
            )?;
            hardware.default_sampler = hardware.sampler(0, Wrap::ClampToEdge, Wrap::ClampToEdge, 0, 0)?;
            // the generic pipelines, while the title starts. a draw that
            // needs one before it is made makes it itself, as before
            if !hardware.waits {
                let generic_warmup = if dynamic.blend {
                    generic_keys(hardware.shades)
                } else {
                    generic_keys_static_blend(hardware.shades)
                };
                for key in generic_warmup {
                    let module = hardware.vertex_module(key.vertex);
                    hardware.compiler.send_generic(Job::Compile(key, module, true));
                }
            }
            // then every pipeline the title used before, so that one first
            // seen in an earlier run is ready before it is drawn again
            let mut used = hardware.kept_pipelines.as_deref().map(|p| read_keys(p, dynamic.blend)).unwrap_or_default();
            // the programs translated before, ready from the first draw,
            // and the pipelines made with them
            if let (Some(cache), true) = (hardware.kept_pipelines.clone(), hardware.shades && hardware.translates && !hardware.waits) {
                let started = std::time::Instant::now();
                let programs = read_translations(&programs_dir(&cache));
                let count = programs.len();
                for (key, source, words) in programs {
                    // a geometry draw's slots, made only when that path is on
                    if (!super::gpu_geometry() || source.contains("vec4 slot_position[3];"))
                        && source.contains("void run_geometry()")
                    {
                        continue;
                    }
                    let module = match hardware.modules.get(&source) {
                        Some(&module) => module,
                        None => {
                            let info = vk::ShaderModuleCreateInfo::default().code(&words);
                            // the words are SPIR-V naga made and validated in an earlier run
                            match hardware.device.create_shader_module(&info, None) {
                                Ok(module) => {
                                    hardware.modules.insert(source, module);
                                    module
                                }
                                Err(_) => continue,
                            }
                        }
                    };
                    hardware.program_of.entry(module).or_insert(key);
                    hardware.translated.insert(key, Translation::Done(module));
                }
                let mut translated = 0;
                for (key, program) in read_translated_keys(&cache) {
                    let matched = hardware.translated.get(&program).copied().or_else(|| {
                        (program.2[21] == MISSING).then(|| {
                            hardware
                                .translated
                                .iter()
                                .find(|((fp, ep, sems), _)| *fp == program.0 && *ep == program.1 && sems[..21] == program.2[..21])
                                .map(|(_, &translation)| translation)
                        })?
                    });
                    if let Some(Translation::Done(module)) = matched {
                        used.push(PipelineKey { vertex: VertexStage::Translated(module), ..key });
                        translated += 1;
                    }
                }
                log::info!(
                    target: "zakuro_gpu::pipelines",
                    "read back {count} translated programs and {translated} pipelines made with them in {:.0} ms",
                    started.elapsed().as_secs_f64() * 1000.0
                );
            }
            if !hardware.waits && !used.is_empty() {
                log::info!(target: "zakuro_gpu::pipelines", "making the {} pipelines the title used before", used.len());
                let mut batch = Vec::with_capacity(used.len());
                for key in used {
                    if key.tess && hardware.tess_shaders.is_none() {
                        continue;
                    }
                    if !hardware.known_keys.insert(key) {
                        continue;
                    }
                    let module = hardware.vertex_module(key.vertex);
                    batch.push(Job::Compile(key, module, true));
                }
                let _ = hardware.compiler.send_batch(batch);
            }
            Ok(hardware)
        }
    }

    /// the GPU it draws with.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// whether it runs vertex shaders.
    pub(crate) fn shades(&self) -> bool {
        self.shades
    }

    /// how many times the console's resolution it draws at.
    pub fn scale(&self) -> u32 {
        self.scale
    }

    pub(crate) fn set_anisotropy(&mut self, anisotropy: u8) {
        self.anisotropy = anisotropy.clamp(1, 16);
    }

    pub(crate) fn set_skip_screen_sync(&mut self, skip: bool) {
        self.skip_screen_sync = skip;
    }

    /// draws at a multiple of the console's resolution from now on, when
    /// the GPU can scale surfaces, and says the one it took.
    pub fn set_scale(&mut self, scale: u32) -> u32 {
        if !self.blits {
            return self.scale;
        }
        // up to MAX_SCALE, and no more than keeps the largest buffers, 1024
        // pixels across, within what the GPU makes
        let next = scale.clamp(1, crate::MAX_SCALE).min((self.max_image_size / 1024).max(1));
        if next == self.scale {
            return self.scale;
        }
        if !self.surfaces.is_empty() || !self.copies.is_empty() || !self.twin_copies.is_empty() {
            let _ = self.submit();
            let _ = self.wait();
            let _queue = self.queue_lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            // SAFETY: queue_lock is held, so neither thread is submitting to the queue
            unsafe {
                let _ = self.device.device_wait_idle();
            }
            drop(_queue);
            self.twin_draws.clear();
            self.twinned_inputs = None;
            self.pending_delta = None;
            self.replay_active = None;
            self.replay_batch = None;
            for slot in &mut self.replay_slots {
                slot.reset_recording();
                slot.last_batch = None;
            }
            self.rendering = None;
            self.reset_command_state();
            self.last_target = None;
            let copies = std::mem::take(&mut self.copies);
            let twin_copies = std::mem::take(&mut self.twin_copies);
            for (_, copy) in copies.into_iter().chain(twin_copies) {
                self.destroy_image(&copy.image);
            }
            for surface in std::mem::take(&mut self.surfaces) {
                self.destroy_image(&surface.image);
                let uprights = [surface.upright, surface.twin_upright].into_iter().flatten().map(|upright| upright.image);
                let inits = surface.twin_init.into_iter().flatten();
                for image in [surface.native, surface.twin].into_iter().flatten().chain(uprights).chain(inits) {
                    self.destroy_image(&image);
                }
                for capture in [surface.capture, surface.screen].into_iter().flatten() {
                    // SAFETY: the GPU is idle and the surface is being dropped
                    unsafe {
                        self.device.destroy_buffer(capture.buffer.buffer, None);
                        self.device.free_memory(capture.buffer.memory, None);
                    }
                }
            }
        }
        self.scale = next;
        self.scale
    }

    /// writes dirty surfaces back to guest memory and switches to `scale`
    /// from the next draw on.
    pub(crate) fn set_scale_with_memory<M: GpuMemory>(&mut self, memory: &mut M, scale: u32, keep: &[(u32, u32)]) -> u32 {
        if !self.blits {
            return self.scale;
        }
        let next = scale.clamp(1, crate::MAX_SCALE).min((self.max_image_size / 1024).max(1));
        if next == self.scale {
            return self.scale;
        }
        let dirty: Vec<usize> = (0..self.surfaces.len())
            .filter(|&i| {
                self.surfaces[i].dirty.is_some()
                    && matches!(self.surfaces[i].kind, Kind::Color(_))
                    && (keep.is_empty()
                        || keep.iter().any(|&(addr, len)| self.surfaces[i].dirty_overlaps(addr, len)))
            })
            .collect();
        if let Err(error) = self.write_back(memory, dirty) {
            log::error!("the GPU could not write back surfaces before changing scale, {error}");
        }
        self.set_scale(next)
    }

    /// a host visible buffer, mapped for as long as it lives. one the host
    /// reads back from is cached, reading uncached memory is slow.
    fn buffer(&self, size: u64, usage: vk::BufferUsageFlags, readback: bool) -> Result<Buffer, String> {
        // SAFETY: plain object creation on our device
        unsafe {
            let buffer = self
                .device
                .create_buffer(
                    &vk::BufferCreateInfo::default().size(size).usage(usage).sharing_mode(vk::SharingMode::EXCLUSIVE),
                    None,
                )
                .map_err(vk_error("create a buffer"))?;
            let requirements = self.device.get_buffer_memory_requirements(buffer);
            let visible = vk::MemoryPropertyFlags::HOST_VISIBLE;
            let allocated = if readback {
                self.allocate(requirements, visible | vk::MemoryPropertyFlags::HOST_CACHED)
                    .or_else(|_| self.allocate(requirements, visible | vk::MemoryPropertyFlags::HOST_COHERENT))
            } else {
                self.allocate(requirements, visible | vk::MemoryPropertyFlags::HOST_COHERENT)
            };
            // what was made goes again when a later step fails
            let (memory, flags) = match allocated {
                Ok(allocated) => allocated,
                Err(error) => {
                    self.device.destroy_buffer(buffer, None);
                    return Err(error);
                }
            };
            let mapped = self.device.bind_buffer_memory(buffer, memory, 0).map_err(vk_error("bind buffer memory")).and_then(|()| {
                self.device.map_memory(memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()).map_err(vk_error("map memory"))
            });
            let mapped = match mapped {
                Ok(mapped) => mapped as *mut u8,
                Err(error) => {
                    self.device.destroy_buffer(buffer, None);
                    self.device.free_memory(memory, None);
                    return Err(error);
                }
            };
            let incoherent = !flags.contains(vk::MemoryPropertyFlags::HOST_COHERENT);
            Ok(Buffer { buffer, memory, size, mapped, incoherent })
        }
    }

    /// finds the first memory type index satisfying `requirements` and `flags`.
    fn find_memory_type(
        &self,
        requirements: vk::MemoryRequirements,
        flags: vk::MemoryPropertyFlags,
    ) -> Result<(u32, vk::MemoryPropertyFlags), String> {
        let types = &self.memory_types.memory_types[..self.memory_types.memory_type_count as usize];
        let index = types
            .iter()
            .enumerate()
            .position(|(i, t)| requirements.memory_type_bits & (1 << i) != 0 && t.property_flags.contains(flags))
            .ok_or("no memory type fits")?;
        Ok((index as u32, types[index].property_flags))
    }

    /// memory with at least flags, and the flags it really has.
    fn allocate(
        &self,
        requirements: vk::MemoryRequirements,
        flags: vk::MemoryPropertyFlags,
    ) -> Result<(vk::DeviceMemory, vk::MemoryPropertyFlags), String> {
        let (index, props) = self.find_memory_type(requirements, flags)?;
        // SAFETY: an allocation of a type the device reported
        let memory = unsafe {
            self.device.allocate_memory(
                &vk::MemoryAllocateInfo::default().allocation_size(requirements.size).memory_type_index(index),
                None,
            )
        }
        .map_err(vk_error("allocate memory"))?;
        Ok((memory, props))
    }

    /// Creates an optimal-tiling HD replacement `vk::Image` + `vk::ImageView`
    /// suballocated from [`Self::replaced_slabs`] (dedicated fallback if a
    /// single image exceeds `SLAB_SIZE`). Does NOT record any layout transition
    /// command yet so callers can cleanly destroy it on staging errors without
    /// leaving dangling handles in the active command buffer.
    fn create_replaced_image(&mut self, width: u32, height: u32, levels: u32) -> Result<ReplacedImage, String> {
        let usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST;
        // SAFETY: plain object creation on our device with validated parameters.
        unsafe {
            let image = self
                .device
                .create_image(
                    &vk::ImageCreateInfo::default()
                        .image_type(vk::ImageType::TYPE_2D)
                        .format(COLOR_FORMAT)
                        .extent(vk::Extent3D { width, height, depth: 1 })
                        .mip_levels(levels)
                        .array_layers(1)
                        .samples(vk::SampleCountFlags::TYPE_1)
                        .tiling(vk::ImageTiling::OPTIMAL)
                        .usage(usage)
                        .sharing_mode(vk::SharingMode::EXCLUSIVE)
                        .initial_layout(vk::ImageLayout::UNDEFINED),
                    None,
                )
                .map_err(vk_error("create an image"))?;
            let requirements = self.device.get_image_memory_requirements(image);
            let (mem_type, _) = match self.find_memory_type(requirements, vk::MemoryPropertyFlags::DEVICE_LOCAL) {
                Ok(found) => found,
                Err(error) => {
                    self.device.destroy_image(image, None);
                    return Err(error);
                }
            };
            let device = &self.device;
            let alloc = match self.replaced_slabs.alloc(mem_type, requirements.size, requirements.alignment, |ty, size| {
                device
                    .allocate_memory(
                        &vk::MemoryAllocateInfo::default().allocation_size(size).memory_type_index(ty),
                        None,
                    )
                    .map_err(vk_error("allocate slab memory"))
            }) {
                Ok(alloc) => alloc,
                Err(error) => {
                    self.device.destroy_image(image, None);
                    return Err(error);
                }
            };
            let range = vk::ImageSubresourceRange::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .level_count(levels)
                .layer_count(1);
            let view = self
                .device
                .bind_image_memory(image, alloc.memory, alloc.offset)
                .map_err(vk_error("bind image memory"))
                .and_then(|()| {
                    self.device
                        .create_image_view(
                            &vk::ImageViewCreateInfo::default()
                                .image(image)
                                .view_type(vk::ImageViewType::TYPE_2D)
                                .format(COLOR_FORMAT)
                                .subresource_range(range),
                            None,
                        )
                        .map_err(vk_error("create an image view"))
                });
            let view = match view {
                Ok(view) => view,
                Err(error) => {
                    self.device.destroy_image(image, None);
                    let device = &self.device;
                    self.replaced_slabs.free(alloc, |memory| device.free_memory(memory, None));
                    return Err(error);
                }
            };
            Ok(ReplacedImage { image, view, alloc })
        }
    }

    /// Destroys a slab-backed (or oversized dedicated) HD replacement image and
    /// returns its allocation to [`Self::replaced_slabs`], automatically freeing
    /// completely empty slabs back to Vulkan.
    fn destroy_replaced_image(&mut self, image: ReplacedImage) {
        // SAFETY: only called once all GPU work referencing `image` has completed.
        unsafe {
            if image.view != vk::ImageView::null() {
                self.device.destroy_image_view(image.view, None);
            }
            self.device.destroy_image(image.image, None);
        }
        let device = &self.device;
        self.replaced_slabs.free(image.alloc, |memory| {
            // SAFETY: `SlabPool::free` only invokes this when a dedicated allocation
            // or a completely empty slab (0 live allocations) is released, and every
            // image in it already finished executing on the GPU before reaching here.
            unsafe { device.free_memory(memory, None) };
        });
    }

    /// an image in device memory, put in the general layout by the batch
    /// being recorded, which it never leaves.
    fn image(&self, width: u32, height: u32, format: vk::Format, usage: vk::ImageUsageFlags, aspect: vk::ImageAspectFlags) -> Result<Image, String> {
        self.image_levels(width, height, 1, format, usage, aspect)
    }

    /// the same with levels sizes, each half the last.
    fn image_levels(
        &self,
        width: u32,
        height: u32,
        levels: u32,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
        aspect: vk::ImageAspectFlags,
    ) -> Result<Image, String> {
        // SAFETY: plain object creation on our device, and a barrier into
        // the command buffer being recorded
        unsafe {
            let image = self
                .device
                .create_image(
                    &vk::ImageCreateInfo::default()
                        .image_type(vk::ImageType::TYPE_2D)
                        .format(format)
                        .extent(vk::Extent3D { width, height, depth: 1 })
                        .mip_levels(levels)
                        .array_layers(1)
                        .samples(vk::SampleCountFlags::TYPE_1)
                        .tiling(vk::ImageTiling::OPTIMAL)
                        .usage(usage)
                        .sharing_mode(vk::SharingMode::EXCLUSIVE)
                        .initial_layout(vk::ImageLayout::UNDEFINED),
                    None,
                )
                .map_err(vk_error("create an image"))?;
            let requirements = self.device.get_image_memory_requirements(image);
            // what was made goes again when a later step fails
            let memory = match self.allocate(requirements, vk::MemoryPropertyFlags::DEVICE_LOCAL) {
                Ok((memory, _)) => memory,
                Err(error) => {
                    self.device.destroy_image(image, None);
                    return Err(error);
                }
            };
            let range = vk::ImageSubresourceRange::default().aspect_mask(aspect).level_count(levels).layer_count(1);
            let needs_view = !(usage
                & (vk::ImageUsageFlags::SAMPLED
                    | vk::ImageUsageFlags::STORAGE
                    | vk::ImageUsageFlags::COLOR_ATTACHMENT
                    | vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT))
                .is_empty();
            let view = self.device.bind_image_memory(image, memory, 0).map_err(vk_error("bind image memory")).and_then(|()| {
                if !needs_view {
                    return Ok(vk::ImageView::null());
                }
                self.device
                    .create_image_view(
                        &vk::ImageViewCreateInfo::default()
                            .image(image)
                            .view_type(vk::ImageViewType::TYPE_2D)
                            .format(format)
                            .subresource_range(range),
                        None,
                    )
                    .map_err(vk_error("create an image view"))
            });
            let view = match view {
                Ok(view) => view,
                Err(error) => {
                    self.device.destroy_image(image, None);
                    self.device.free_memory(memory, None);
                    return Err(error);
                }
            };
            let depth_views = if usage.contains(vk::ImageUsageFlags::SAMPLED)
                && aspect.contains(vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL)
            {
                let make_aspect_view = |a: vk::ImageAspectFlags| {
                    self.device.create_image_view(
                        &vk::ImageViewCreateInfo::default()
                            .image(image)
                            .view_type(vk::ImageViewType::TYPE_2D)
                            .format(format)
                            .subresource_range(vk::ImageSubresourceRange::default().aspect_mask(a).level_count(levels).layer_count(1)),
                        None,
                    )
                };
                match (make_aspect_view(vk::ImageAspectFlags::DEPTH), make_aspect_view(vk::ImageAspectFlags::STENCIL)) {
                    (Ok(dv), Ok(sv)) => Some((dv, sv)),
                    (Ok(dv), Err(_)) => {
                        self.device.destroy_image_view(dv, None);
                        None
                    }
                    (Err(_), Ok(sv)) => {
                        self.device.destroy_image_view(sv, None);
                        None
                    }
                    (Err(_), Err(_)) => None,
                }
            } else {
                None
            };
            let barrier = [vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::NONE)
                .dst_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                .dst_access_mask(vk::AccessFlags2::MEMORY_READ | vk::AccessFlags2::MEMORY_WRITE)
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::GENERAL)
                .image(image)
                .subresource_range(range)];
            self.cmd_pipeline_barrier2(&vk::DependencyInfo::default().image_memory_barriers(&barrier));
            Ok(Image { image, memory, view, depth_views })
        }
    }

    #[inline]
    unsafe fn cmd_begin_rendering(&self, info: &vk::RenderingInfo<'_>) {
        match &self.dynamic_rendering {
            Some(khr) => khr.cmd_begin_rendering(self.commands, info),
            None => self.device.cmd_begin_rendering(self.commands, info),
        }
    }

    #[inline]
    unsafe fn cmd_end_rendering(&self) {
        match &self.dynamic_rendering {
            Some(khr) => khr.cmd_end_rendering(self.commands),
            None => self.device.cmd_end_rendering(self.commands),
        }
    }

    #[inline]
    unsafe fn pipeline_barrier2(
        device: &ash::Device,
        sync2: Option<&ash::khr::synchronization2::Device>,
        commands: vk::CommandBuffer,
        info: &vk::DependencyInfo<'_>,
    ) {
        match sync2 {
            Some(khr) => khr.cmd_pipeline_barrier2(commands, info),
            None => device.cmd_pipeline_barrier2(commands, info),
        }
    }

    #[inline]
    unsafe fn write_timestamp2(
        device: &ash::Device,
        sync2: Option<&ash::khr::synchronization2::Device>,
        commands: vk::CommandBuffer,
        stage: vk::PipelineStageFlags2,
        pool: vk::QueryPool,
        query: u32,
    ) {
        match sync2 {
            Some(khr) => khr.cmd_write_timestamp2(commands, stage, pool, query),
            None => device.cmd_write_timestamp2(commands, stage, pool, query),
        }
    }

    #[inline]
    unsafe fn cmd_pipeline_barrier2(&self, info: &vk::DependencyInfo<'_>) {
        Self::pipeline_barrier2(&self.device, self.sync2.as_ref(), self.commands, info);
    }

    #[inline]
    unsafe fn cmd_write_timestamp2(&self, commands: vk::CommandBuffer, stage: vk::PipelineStageFlags2, pool: vk::QueryPool, query: u32) {
        Self::write_timestamp2(&self.device, self.sync2.as_ref(), commands, stage, pool, query);
    }

    fn destroy_image(&self, image: &Image) {
        // SAFETY: only called once the GPU is done with the image
        unsafe {
            if let Some((dv, sv)) = image.depth_views {
                self.device.destroy_image_view(dv, None);
                self.device.destroy_image_view(sv, None);
            }
            if image.view != vk::ImageView::null() {
                self.device.destroy_image_view(image.view, None);
            }
            self.device.destroy_image(image.image, None);
            self.device.free_memory(image.memory, None);
        }
    }

    fn reset_command_state(&mut self) {
        self.last_draw_state = None;
        self.pushed_descriptors = [None; GRAPHICS_BINDINGS];
        self.bound_index_buffer = None;
    }

    fn begin(&mut self) -> Result<(), String> {
        if !self.recording {
            self.push.ensure_ready(&self.device)?;
            // SAFETY: the command buffer is not in use, the last batch was
            // waited for
            unsafe {
                self.device
                    .begin_command_buffer(
                        self.commands,
                        &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                    )
                    .map_err(vk_error("begin a command buffer"))?;
            }
            self.recording = true;
            self.reset_command_state();
            self.start_timing()?;
            // the batch before may still be running
            self.unfenced = true;
            self.barrier();
        }
        Ok(())
    }

    /// stamps the start of a batch, when its time is being measured.
    fn start_timing(&mut self) -> Result<(), String> {
        let commands = self.commands;
        let Some(timing) = &mut self.timing else { return Ok(()) };
        let pool = match timing.pools.get_mut(&commands) {
            Some((pool, marks)) => {
                marks.clear();
                *pool
            }
            None => {
                let info = vk::QueryPoolCreateInfo::default().query_type(vk::QueryType::TIMESTAMP).query_count(TIMESTAMPS);
                // SAFETY: a pool of ours, made once per command buffer
                let pool = unsafe { self.device.create_query_pool(&info, None) }.map_err(vk_error("create a query pool"))?;
                timing.pools.insert(commands, (pool, Vec::new()));
                pool
            }
        };
        timing.current = Work::Other;
        timing.current_class = u32::MAX;
        if timing.per_draw {
            let pool = match timing.draw_counts.get_mut(&commands) {
                Some((pool, classes)) => {
                    classes.clear();
                    *pool
                }
                None => {
                    let info = vk::QueryPoolCreateInfo::default()
                        .query_type(vk::QueryType::PIPELINE_STATISTICS)
                        .query_count(TIMESTAMPS)
                        .pipeline_statistics(vk::QueryPipelineStatisticFlags::FRAGMENT_SHADER_INVOCATIONS);
                    // SAFETY: a pool of ours, made once per command buffer
                    let pool = unsafe { self.device.create_query_pool(&info, None) }.map_err(vk_error("create a query pool"))?;
                    timing.draw_counts.insert(commands, (pool, Vec::new()));
                    pool
                }
            };
            // SAFETY: recording, outside rendering
            unsafe { self.device.cmd_reset_query_pool(commands, pool, 0, TIMESTAMPS) };
        }
        // SAFETY: recording, outside rendering
        unsafe {
            self.device.cmd_reset_query_pool(commands, pool, 0, TIMESTAMPS);
            Self::write_timestamp2(&self.device, self.sync2.as_ref(), commands, vk::PipelineStageFlags2::ALL_COMMANDS, pool, 0);
        }
        if let Some(statistics) = &mut timing.statistics {
            let pool = match statistics.get(&commands) {
                Some(&pool) => pool,
                None => {
                    let info = vk::QueryPoolCreateInfo::default()
                        .query_type(vk::QueryType::PIPELINE_STATISTICS)
                        .query_count(1)
                        .pipeline_statistics(STATISTICS);
                    // SAFETY: a pool of ours, made once per command buffer
                    let pool = unsafe { self.device.create_query_pool(&info, None) }.map_err(vk_error("create a query pool"))?;
                    statistics.insert(commands, pool);
                    pool
                }
            };
            // SAFETY: recording, outside rendering, ended before submitting
            unsafe {
                self.device.cmd_reset_query_pool(commands, pool, 0, 1);
                self.device.cmd_begin_query(commands, pool, 0, vk::QueryControlFlags::empty());
            }
        }
        Ok(())
    }

    /// the GPU starts on another kind of work, the time since the last
    /// stamp goes to the kind before. ended stamps the end of the batch.
    fn mark(&mut self, work: Work, ended: bool) {
        let commands = self.commands;
        let Some(pool_and_len) = self.timing.as_mut().and_then(|timing| {
            if !self.recording || (timing.current == work && !ended) {
                return None;
            }
            let prev = (timing.current, timing.current_class);
            timing.current = work;
            timing.current_class = if work == Work::Draw { self.draw_class } else { u32::MAX };
            let (pool, marks) = timing.pools.get_mut(&commands)?;
            if (marks.len() as u32) + 1 < TIMESTAMPS {
                let query = marks.len() as u32 + 1;
                marks.push(prev);
                Some((*pool, query))
            } else {
                None
            }
        }) else {
            return;
        };
        // SAFETY: recording, the query was reset when the batch began
        unsafe { self.cmd_write_timestamp2(commands, vk::PipelineStageFlags2::ALL_COMMANDS, pool_and_len.0, pool_and_len.1) };
    }

    /// adds up a finished batch's times, and logs them every so many.
    fn add_times(&mut self, commands: vk::CommandBuffer) -> Result<(), String> {
        let barriers = std::mem::take(&mut self.barriers);
        let renderings = std::mem::take(&mut self.renderings);
        let draws = std::mem::take(&mut self.draws);
        let Some(timing) = &mut self.timing else { return Ok(()) };
        let Some((pool, marks)) = timing.pools.get_mut(&commands) else { return Ok(()) };
        if !marks.is_empty() {
            let mut stamps = vec![0u64; marks.len() + 1];
            // SAFETY: the batch finished, its fence was waited for
            unsafe {
                self.device
                    .get_query_pool_results(*pool, 0, &mut stamps, vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WAIT)
                    .map_err(vk_error("read timestamps"))?;
            }
            for (i, &(work, class)) in marks.iter().enumerate() {
                let ms = stamps[i + 1].wrapping_sub(stamps[i]) as f64 * timing.period / 1e6;
                timing.totals[work as usize] += ms;
                if timing.per_draw && work == Work::Draw {
                    let entry = timing.by_class.entry(class).or_insert((0.0, 0));
                    entry.0 += ms;
                    entry.1 += 1;
                }
            }
            // the GPU's time between the last batch's end and this one's
            // start, and from the first batch logged to this one's end
            let (first, last) = (stamps[0], stamps[marks.len()]);
            if timing.last_end != 0 && first > timing.last_end {
                let gap = (first - timing.last_end) as f64 * timing.period / 1e6;
                timing.gaps += gap;
                timing.longest_gap = timing.longest_gap.max(gap);
            }
            if timing.span_start == 0 {
                timing.span_start = first;
            }
            timing.last_end = last;
            marks.clear();
        }
        if let Some((pool, classes)) = timing.draw_counts.get_mut(&commands) {
            if !classes.is_empty() {
                let mut counts = vec![0u64; classes.len()];
                // SAFETY: the batch finished, its fence was waited for
                unsafe {
                    self.device
                        .get_query_pool_results(*pool, 0, &mut counts, vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WAIT)
                        .map_err(vk_error("read fragment counts"))?;
                }
                for (&class, &count) in classes.iter().zip(&counts) {
                    *timing.class_fragments.entry(class).or_insert(0) += count;
                }
                classes.clear();
            }
        }
        if let Some(&pool) = timing.statistics.as_ref().and_then(|statistics| statistics.get(&commands)) {
            let mut values = [[0u64; 4]];
            // SAFETY: the batch finished, its fence was waited for
            unsafe {
                self.device
                    .get_query_pool_results(pool, 0, &mut values, vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WAIT)
                    .map_err(vk_error("read pipeline statistics"))?;
            }
            for (count, value) in timing.counts.iter_mut().zip(values[0]) {
                *count += value;
            }
        }
        timing.barriers += barriers;
        timing.renderings += renderings;
        timing.draws += draws;
        timing.batches += 1;
        if timing.batches == TIMED_BATCHES {
            let total: f64 = timing.totals.iter().sum();
            let parts: Vec<String> = WORK_NAMES
                .iter()
                .zip(timing.totals)
                .filter(|&(_, ms)| ms > 0.0)
                .map(|(name, ms)| format!("{name} {ms:.1}"))
                .collect();
            let shaded = match timing.statistics {
                Some(_) => {
                    let millions = timing.counts.map(|count| count as f64 / 1e6);
                    format!(
                        ", shaded {:.2}M vertices, {:.2}M primitives, {:.2}M fragments, {:.2}M compute",
                        millions[0], millions[1], millions[2], millions[3]
                    )
                }
                None => String::new(),
            };
            let [(room, rooms), (done, dones)] = timing.waited;
            let span = timing.last_end.wrapping_sub(timing.span_start) as f64 * timing.period / 1e6;
            log::info!(
                target: "zakuro_gpu::times",
                "GPU span over {TIMED_BATCHES} batches: {span:.1} ms, between batches {:.1} ms, the longest gap {:.1} ms",
                timing.gaps,
                timing.longest_gap
            );
            timing.span_start = 0;
            timing.gaps = 0.0;
            timing.longest_gap = 0.0;
            log::info!(
                target: "zakuro_gpu::times",
                "GPU over {TIMED_BATCHES} batches: {total:.1} ms, {}, {} barriers, {} render passes, {} draws{shaded}, \
                 the host waited {room:.1} ms for room {rooms} times and {done:.1} ms for work done {dones} times",
                parts.join(", "),
                timing.barriers,
                timing.renderings,
                timing.draws
            );
            {
                let mut ends = RENDER_ENDS.lock().unwrap_or_else(PoisonError::into_inner);
                let mut list: Vec<(u32, u32)> = std::mem::take(&mut *ends).into_iter().collect();
                list.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
                let list: Vec<String> = list.iter().map(|(line, n)| format!("line {line}: {n}")).collect();
                log::info!(target: "zakuro_gpu::times", "renderings ended by hardware.rs {}", list.join(", "));
            }
            if timing.per_draw {
                let mut classes: Vec<(u32, (f64, u32))> = timing.by_class.drain().collect();
                classes.sort_by(|a, b| b.1 .0.total_cmp(&a.1 .0));
                let mut fragments = std::mem::take(&mut timing.class_fragments);
                for (class, (ms, draws)) in classes.iter().take(14) {
                    let count = fragments.remove(class).unwrap_or(0);
                    log::info!(
                        target: "zakuro_gpu::times",
                        "  draws {ms:.1} ms in {draws} ({:.0} us each), {:.2}M fragments ({:.1} ns each): lighting {} depth-in-shader {} units {:03b} proctex {} alpha test {} blend {} target {}x{}",
                        ms * 1000.0 / *draws as f64,
                        count as f64 / 1e6,
                        if count > 0 { ms * 1e6 / count as f64 } else { 0.0 },
                        class & 1,
                        (class >> 1) & 1,
                        (class >> 2) & 7,
                        (class >> 5) & 1,
                        (class >> 6) & 1,
                        (class >> 7) & 1,
                        ((class >> 8) & 0xFF) * 8,
                        ((class >> 16) & 0xFF) * 8,
                    );
                }
            }
            timing.waited = [(0.0, 0); 2];
            timing.totals = [0.0; WORK_NAMES.len()];
            timing.batches = 0;
            timing.barriers = 0;
            timing.renderings = 0;
            timing.draws = 0;
            timing.counts = [0; 4];
        }
        Ok(())
    }

    /// makes everything recorded so far visible to everything after it,
    /// unless nothing was recorded since the last time.
    fn barrier(&mut self) {
        if !std::mem::take(&mut self.unfenced) {
            return;
        }
        // ZAKURO_NARROW_BARRIER=1 names the writes the GPU makes, drawing,
        // copying and its compute shaders, and the reads and writes after
        // them, rather than all memory, so a driver can leave the caches
        // nothing wrote alone (a test of what the broad one costs)
        static NARROW: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let barrier = if *NARROW.get_or_init(|| std::env::var_os("ZAKURO_NARROW_BARRIER").is_some()) {
            use vk::{AccessFlags2 as A, PipelineStageFlags2 as S};
            [vk::MemoryBarrier2::default()
                .src_stage_mask(S::COLOR_ATTACHMENT_OUTPUT | S::EARLY_FRAGMENT_TESTS | S::LATE_FRAGMENT_TESTS | S::ALL_TRANSFER | S::COMPUTE_SHADER)
                .src_access_mask(A::COLOR_ATTACHMENT_WRITE | A::DEPTH_STENCIL_ATTACHMENT_WRITE | A::TRANSFER_WRITE | A::SHADER_STORAGE_WRITE)
                .dst_stage_mask(
                    S::VERTEX_INPUT | S::VERTEX_SHADER | S::FRAGMENT_SHADER | S::COLOR_ATTACHMENT_OUTPUT | S::EARLY_FRAGMENT_TESTS
                        | S::LATE_FRAGMENT_TESTS | S::ALL_TRANSFER | S::COMPUTE_SHADER,
                )
                .dst_access_mask(
                    A::VERTEX_ATTRIBUTE_READ | A::INDEX_READ | A::UNIFORM_READ | A::SHADER_SAMPLED_READ | A::SHADER_STORAGE_READ
                        | A::SHADER_STORAGE_WRITE | A::COLOR_ATTACHMENT_READ | A::COLOR_ATTACHMENT_WRITE
                        | A::DEPTH_STENCIL_ATTACHMENT_READ | A::DEPTH_STENCIL_ATTACHMENT_WRITE | A::TRANSFER_READ | A::TRANSFER_WRITE,
                )]
        } else {
            [vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                .dst_access_mask(vk::AccessFlags2::MEMORY_READ | vk::AccessFlags2::MEMORY_WRITE)]
        };
        self.barriers += 1;
        // what it takes is timed on its own, then the work before goes on
        let work = self.timing.as_ref().map(|timing| timing.current);
        self.mark(Work::Barrier, false);
        // SAFETY: recording is on whenever this is called
        unsafe { self.cmd_pipeline_barrier2(&vk::DependencyInfo::default().memory_barriers(&barrier)) };
        if let Some(work) = work {
            self.mark(work, false);
        }
    }

    /// ends the rendering, and draws what waits to go into twins, before
    /// anything else reads or writes them.
    #[track_caller]
    fn end_rendering(&mut self) {
        if self.rendering.take().is_some() {
            if self.timing.is_some() {
                let line = std::panic::Location::caller().line();
                let mut ends = RENDER_ENDS.lock().unwrap_or_else(PoisonError::into_inner);
                *ends.entry(line).or_insert(0) += 1;
            }
            // SAFETY: rendering was begun in this command buffer
            unsafe { self.cmd_end_rendering() };
        }
        if !self.twin_draws.is_empty() {
            self.draw_twins();
        }
    }

    /// records the draws waiting to go into twins, each run of them into
    /// the same buffers in a rendering of its own. what they read was made
    /// before the rendering they follow, behind its barrier, and nothing
    /// else wrote the twins since.
    fn draw_twins(&mut self) {
        let was = self.timing.as_ref().map(|t| t.current);
        self.mark(Work::Draw, false);
        let draws = std::mem::take(&mut self.twin_draws);
        let mut into = None;
        for recorded in &draws {
            let buffers = (recorded.color, recorded.depth);
            if into != Some(buffers) {
                if into.take().is_some() {
                    // SAFETY: begun below in this command buffer
                    unsafe { self.cmd_end_rendering() };
                    self.unfenced = true;
                    self.barrier();
                }
                let twin = |index: usize| self.surfaces[index].twin.as_ref().map(|twin| twin.view);
                let Some(color) = twin(recorded.color) else { continue };
                let depth = match recorded.depth {
                    Some(index) => match twin(index) {
                        Some(view) => Some(view),
                        None => continue,
                    },
                    None => None,
                };
                let twin_scale = self.surfaces[recorded.color].twin_scale;
                self.begin_rendering_into(recorded.color, color, depth, twin_scale);
                into = Some(buffers);
            }
            self.record(recorded);
        }
        if into.is_some() {
            // SAFETY: begun above in this command buffer
            unsafe { self.cmd_end_rendering() };
        }
        self.unfenced = true;
        self.twin_draws = draws;
        self.twin_draws.clear();
        if let Some(work) = was {
            self.mark(work, false);
        }
    }

    /// flush threshold for the current ring, keeping at least `RING_MIN_HEADROOM` free for one draw.
    fn ring_flush(&self) -> u64 {
        (self.ring.size / 2).min(self.ring.size.saturating_sub(RING_MIN_HEADROOM))
    }

    /// room for size bytes in the ring, where it starts.
    fn stage(&mut self, size: u64, align: u64) -> Result<u64, String> {
        let offset = self.used.next_multiple_of(align);
        if offset + size > self.ring.size {
            if self.used == 0 && offset + size <= RING_MAX {
                let needed = (offset + size).next_power_of_two().clamp(RING_INITIAL, RING_MAX);
                let grown = self.buffer(needed, ring_usage(), false)?;
                let old = std::mem::replace(&mut self.ring, grown);
                self.destroy_buffer(&old);
                self.ring_target_size = self.ring_target_size.max(needed);
            } else {
                return Err(format!("a draw needs {size} more bytes than a batch has"));
            }
        }
        self.used = offset + size;
        Ok(offset)
    }

    /// where the batch holds a block's words, staged here unless they are
    /// the words of the last block of its kind, which draws in a row mostly
    /// share, the GPU reading those again. the ring is memory the CPU
    /// writes past its caches, slower than gathering the words and
    /// comparing them, and it takes a run of whole lines best, so the words
    /// go in at once.
    fn stage_block(&mut self, block: &mut Block, size: u64, align: u64) -> Result<u64, String> {
        debug_assert_eq!(block.words.len() as u64 * 4, size);
        if let Some(at) = block.staged() {
            return Ok(at);
        }
        let offset = self.stage(size, align)?;
        // the words as they lie in memory, which is little-endian where this
        // runs, copied in one go: the staging buffer is not cached memory
        #[cfg(target_endian = "little")]
        {
            // SAFETY: the ring range was staged for these words
            unsafe { std::ptr::copy_nonoverlapping(block.words.as_ptr() as *const u8, self.ring(offset, size).as_mut_ptr(), size as usize) };
        }
        #[cfg(not(target_endian = "little"))]
        for (out, word) in self.ring(offset, size).as_chunks_mut::<4>().0.iter_mut().zip(&block.words) {
            *out = word.to_le_bytes();
        }
        block.staged_at(offset);
        Ok(offset)
    }

    /// stages `self.uniforms` into the ring buffer, reusing the last staged
    /// offset when unchanged without touching or comparing the zeroed lighting
    /// slice on consecutive unlit draws.
    fn stage_uniforms(&mut self) -> Result<u64, String> {
        debug_assert_eq!(self.uniforms.words.len(), UNIFORM_WORDS);
        if let Some(at) = self.uniforms.staged() {
            return Ok(at);
        }
        let offset = self.stage(UNIFORM_SIZE, self.uniform_alignment)?;
        let words = &self.uniforms.words;
        #[cfg(target_endian = "little")]
        {
            // SAFETY: the ring range was staged for these words
            unsafe {
                std::ptr::copy_nonoverlapping(
                    words.as_ptr() as *const u8,
                    self.ring.mapped.add(offset as usize),
                    UNIFORM_SIZE as usize,
                );
            }
        }
        #[cfg(not(target_endian = "little"))]
        {
            // SAFETY: the ring range was staged for these words
            let dst = unsafe { std::slice::from_raw_parts_mut(self.ring.mapped.add(offset as usize), UNIFORM_SIZE as usize) };
            for (out, word) in dst.as_chunks_mut::<4>().0.iter_mut().zip(words) {
                *out = word.to_le_bytes();
            }
        }
        self.uniforms.staged_at(offset);
        Ok(offset)
    }

    fn ring(&mut self, offset: u64, size: u64) -> &mut [u8] {
        // SAFETY: the ring is mapped for its whole size and stage kept the
        // range inside it, the GPU is not reading it while this batch is
        // being recorded
        unsafe { std::slice::from_raw_parts_mut(self.ring.mapped.add(offset as usize), size as usize) }
    }

    /// the surface for a guest buffer, matching guest memory.
    fn surface<M: GpuMemory>(
        &mut self,
        memory: &mut M,
        addr: u32,
        size: (u32, u32),
        kind: Kind,
        tiled: bool,
    ) -> Result<usize, String> {
        self.surface_rows(memory, addr, size, kind, tiled, None)
    }

    /// the surface for a guest buffer, matching guest memory over the rows
    /// of memory given, or all of them.
    /// clears rows of memory of a surface to one pixel, on the GPU.
    fn clear_rows(&mut self, index: usize, rows: (u32, u32), pixel: &[u8]) -> Result<(), String> {
        self.begin()?;
        self.mark(Work::Clear, false);
        self.end_rendering();
        self.barrier();
        self.clear_rows_of(index, self.surface_view(index, false), rows, pixel, self.surfaces[index].scale);
        // and in between, where it has a twin
        if self.replay_mode && self.twins {
            let slot = &mut self.replay_slots[self.replay_build];
            if slot.is_twinned(index) && !slot.overflowed {
                let mut bytes = [0u8; 4];
                let len = pixel.len().min(4);
                bytes[..len].copy_from_slice(&pixel[..len]);
                slot.ops.push(ReplayOp::ClearRows {
                    surface: index,
                    rows,
                    pixel: bytes,
                    pixel_len: len as u8,
                });
                slot.bump_gen(index);
            }
        } else if self.surfaces[index].twinned {
            let twin_scale = self.surfaces[index].twin_scale;
            self.clear_rows_of(index, self.surface_view(index, true), rows, pixel, twin_scale);
        }
        self.uploads = true;
        self.surfaces[index].depth_3d_draws = 0;
        self.surfaces[index].post_fx_applied = false;
        Ok(())
    }

    /// records clearing rows of a surface's image or its twin's.
    fn clear_rows_of(&mut self, index: usize, view: vk::ImageView, rows: (u32, u32), pixel: &[u8], scale: u32) {
        let surface = &self.surfaces[index];
        let (width, height, kind) = (surface.width, surface.height, surface.kind);
        self.renderings += 1;
        let attachment = [vk::RenderingAttachmentInfo::default()
            .image_view(view)
            .image_layout(vk::ImageLayout::GENERAL)
            .load_op(vk::AttachmentLoadOp::LOAD)
            .store_op(vk::AttachmentStoreOp::STORE)];
        let area = vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent: vk::Extent2D { width: width * scale, height: height * scale } };
        let info = vk::RenderingInfo::default().render_area(area).layer_count(1);
        let (info, clear) = match kind {
            Kind::Color(format) => {
                let rgba = format.decode(pixel).map(|c| c as f32 / 255.0);
                let clear = vk::ClearAttachment::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .color_attachment(0)
                    .clear_value(vk::ClearValue { color: vk::ClearColorValue { float32: rgba } });
                (info.color_attachments(&attachment), clear)
            }
            Kind::Depth(sample) => {
                let (depth, stencil) = match sample {
                    2 => (((u16::from_le_bytes([pixel[0], pixel[1]]) as u64 * 0xFF_FFFF + 0x7FFF) / 0xFFFF) as u32, 0),
                    3 => (u32::from_le_bytes([pixel[0], pixel[1], pixel[2], 0]), 0),
                    _ => (u32::from_le_bytes([pixel[0], pixel[1], pixel[2], 0]), pixel[3] as u32),
                };
                let value = vk::ClearDepthStencilValue { depth: float_depth(depth), stencil };
                let clear = vk::ClearAttachment::default()
                    .aspect_mask(vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL)
                    .clear_value(vk::ClearValue { depth_stencil: value });
                (info.depth_attachment(&attachment[0]).stencil_attachment(&attachment[0]), clear)
            }
        };
        // rows of memory run down from the window's top, which is the
        // image's last row
        let rect = [vk::ClearRect::default()
            .rect(vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: ((height - rows.1) * scale) as i32 },
                extent: vk::Extent2D { width: width * scale, height: (rows.1 - rows.0) * scale },
            })
            .layer_count(1)];
        // SAFETY: recording, outside rendering, on an image in the general
        // layout made to be rendered into, the rectangle inside it
        unsafe {
            self.unfenced = true;
            self.cmd_begin_rendering(&info);
            self.device.cmd_clear_attachments(self.commands, &[clear], &rect);
            self.cmd_end_rendering();
        }
    }

    /// the height of the tallest surface of a kind at an address and width,
    /// at least height, the one a draw of that height goes into.
    fn taller(&self, addr: u32, kind: Kind, width: u32, height: u32) -> u32 {
        self.surfaces
            .iter()
            .filter(|s| s.addr == addr && s.kind == kind && s.tiled && s.width == width)
            .map(|s| s.height)
            .fold(height, u32::max)
    }

    fn surface_scale(&self, width: u32, height: u32, tiled: bool) -> u32 {
        if tiled && width <= 128 && height <= 256 && one_x_bloom() {
            1
        } else {
            self.scale
        }
    }

    fn surface_twin_scale(&self, scale: u32) -> u32 {
        if scale <= 1 || !self.blits || !self.depth_blits {
            scale
        } else {
            #[cfg(test)]
            let mixed = self.mixed_twin_scale;
            #[cfg(not(test))]
            let mixed = false;
            configured_twin_scale(scale, mixed)
        }
    }

    fn surface_rows<M: GpuMemory>(
        &mut self,
        memory: &mut M,
        addr: u32,
        (width, height): (u32, u32),
        kind: Kind,
        tiled: bool,
        rows: Option<(u32, u32)>,
    ) -> Result<usize, String> {
        let index = match self
            .surfaces
            .iter()
            .position(|s| s.addr == addr && s.width == width && s.height == height && s.kind == kind && s.tiled == tiled)
        {
            Some(index) => index,
            None => {
                // `image()` records an initial layout barrier that must happen outside dynamic rendering.
                self.end_rendering();
                let scale = self.surface_scale(width, height, tiled);
                let twin_scale = self.surface_twin_scale(scale);
                let (format, usage, aspect) = surface_image(
                    kind,
                    self.depth_format,
                    self.depth_samples || self.depth_post_fx_sampled,
                );
                let image = self.image(width * scale, height * scale, format, usage, aspect)?;
                let native = match scale {
                    1 => None,
                    // scaled on the CPU on its way to and from memory
                    _ if matches!(kind, Kind::Depth(_)) && !self.depth_blits => None,
                    _ => {
                        let usage = vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST;
                        Some(self.image(width, height, format, usage, aspect)?)
                    }
                };
                self.uploads = true;
                self.surfaces.push(Surface {
                    image,
                    addr,
                    width,
                    height,
                    scale,
                    twin_scale,
                    kind,
                    tiled,
                    shadow: Vec::new(),
                    pixel: None,
                    checked: false,
                    dirty: None,
                    guarded: None,
                    write_guarded: None,
                    cleared: None,
                    stale: None,
                    capture: None,
                    native,
                    screen: None,
                    upright: None,
                    generation: 0,
                    twin: None,
                    twinned: false,
                    twin_generation: 0,
                    cleared_to: None,
                    twin_upright: None,
                    twin_init: [const { Vec::new() }; REPLAY_SLOTS],
                    overdrawn_epoch: 0,
                    overdrawn_rows: None,
                    overdrawn_pair: None,
                    depth_3d_draws: 0,
                    paired_depth: None,
                    depth_clear_value: 1.0,
                    post_fx_applied: false,
                });
                self.last_target = None;
                self.surfaces.len() - 1
            }
        };
        if self.surfaces[index].checked {
            return Ok(index);
        }
        // what another surface over the same memory drew has to reach guest
        // memory before this one reads it, where this one is used
        let size = self.surfaces[index].size();
        let row = self.surfaces[index].row_bytes();
        let (from, to) = rows.map_or((addr, size), |(start, end)| (addr + start * row, (end - start) * row));
        let (s_row, s_kind, s_tiled) = (self.surfaces[index].row_bytes(), self.surfaces[index].kind, self.surfaces[index].tiled);
        let mut others = Vec::new();
        for i in 0..self.surfaces.len() {
            if i != index && self.surfaces[i].dirty_overlaps(from, to) {
                let o = &mut self.surfaces[i];
                if o.row_bytes() != s_row || o.kind != s_kind || o.tiled != s_tiled {
                    o.dirty = None;
                    o.guarded = None;
                    o.write_guarded = None;
                    o.cleared = None;
                } else {
                    others.push(i);
                }
            }
        }
        if !others.is_empty() {
            static LOGGED_OVERLAP: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = LOGGED_OVERLAP.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if n < 30 {
                let s = &self.surfaces[index];
                let other_desc: Vec<String> = others
                    .iter()
                    .map(|&i| {
                        let o = &self.surfaces[i];
                        format!(
                            "#{i}(addr=0x{:08X}..0x{:08X} {}x{} {:?} tiled={} dirty={:?} cleared={:?} stale={:?} cap={})",
                            o.addr,
                            o.addr + o.size(),
                            o.width,
                            o.height,
                            o.kind,
                            o.tiled,
                            o.dirty,
                            o.cleared,
                            o.stale,
                            o.captured().is_some()
                        )
                    })
                    .collect();
                log::info!(
                    target: "zakuro_gpu::waits",
                    "BACK_OVERLAP #{n}: req #{index}(addr=0x{:08X}..0x{:08X} {}x{} {:?} tiled={} rows={:?} dirty={:?} stale={:?}) overlaps [{}]",
                    s.addr,
                    s.addr + s.size(),
                    s.width,
                    s.height,
                    s.kind,
                    s.tiled,
                    rows,
                    s.dirty,
                    s.stale,
                    other_desc.join(", ")
                );
            }
            crate::stats::write_back(crate::stats::BACK_OVERLAP, others.len());
            self.write_back(memory, others)?;
            self.begin()?;
        }
        // into the last lookup's buffer, a surface's worth of bytes allocated
        // for each costs more than reading them. compared in place where
        // memory is in one piece, most lookups find nothing changed
        let mut bytes = std::mem::take(&mut self.scratch);
        let whole = 0..size as usize;
        // bytes a fill wrote can hold what the shadow does, and still be
        // newer than the image
        let stale = self.surfaces[index].stale.is_some();
        let same = !stale && memory.slice(addr, size as usize).is_some_and(|now| self.surfaces[index].shadows(whole.clone(), now));
        if !same {
            bytes.resize(size as usize, 0);
            memory.read(addr, &mut bytes);
        }
        if !same && (stale || !self.surfaces[index].shadows(whole, &bytes)) {
            if self.surfaces[index].dirty.is_some() {
                // memory changed beside rows the GPU drew and it lacks, which
                // an upload alone would lose. they come down first, along
                // with what changed
                crate::stats::write_back(crate::stats::BACK_BESIDE, 1);
                self.write_back(memory, vec![index])?;
                self.begin()?;
                memory.read(addr, &mut bytes);
            }
            self.upload(index, &bytes)?;
            self.surfaces[index].keep(&bytes);
        }
        self.scratch = bytes;
        self.surfaces[index].checked = true;
        self.checked_epoch += 1;
        Ok(index)
    }

    /// the GPU drew rows of a surface, which other surfaces over the same
    /// memory hold older, the next use of one looks at memory again, after
    /// what this one drew is written back. the other buffer of the same draw
    /// is left alone, titles pack color and depth next to each other.
    fn overdrawn(&mut self, index: usize, (start, end): (u32, u32), pair: Option<usize>) {
        let s = &self.surfaces[index];
        // whole rows of tiles, as a draw changes tiled memory
        let rows = ((start / 8 * 8).min(s.height), end.div_ceil(8).saturating_mul(8).min(s.height));
        let same_epoch = s.overdrawn_epoch == self.checked_epoch;
        let pair_covered = s.overdrawn_pair == pair || s.overdrawn_pair.is_none();
        if same_epoch && pair_covered && s.overdrawn_rows.is_some_and(|(from, to)| from <= rows.0 && to >= rows.1) {
            return;
        }
        let row = s.row_bytes();
        let (addr, len) = (s.addr + rows.0 * row, rows.1.saturating_sub(rows.0) * row);
        for i in 0..self.surfaces.len() {
            if i != index && Some(i) != pair && self.surfaces[i].overlaps(addr, len) {
                self.surfaces[i].checked = false;
            }
        }
        let s = &mut self.surfaces[index];
        if same_epoch && s.overdrawn_pair == pair {
            s.overdrawn_rows = Some(match s.overdrawn_rows {
                Some((from, to)) => (from.min(rows.0), to.max(rows.1)),
                None => rows,
            });
        } else {
            s.overdrawn_epoch = self.checked_epoch;
            s.overdrawn_rows = Some(rows);
            s.overdrawn_pair = pair;
        }
    }

    /// whether draws go into twins.
    pub(crate) fn twins(&self) -> bool {
        self.twins
    }

    /// waits for every in-flight batch referencing any replay slot before
    /// clearing its recording state, preventing live 30 <-> 60 transitions from
    /// overwriting a replay buffer while the GPU is still accessing it.
    fn reset_all_replay_slots(&mut self) {
        for slot in &mut self.replay_slots {
            slot.batch_dirty = false;
        }
        for idx in 0..self.replay_slots.len() {
            if let Some(batch) = self.replay_slots[idx].last_batch.take() {
                if batch < self.batch {
                    let _ = self.wait_for(batch);
                }
            }
            self.replay_slots[idx].reset_recording();
        }
    }

    /// draws pictures in between into twins of the surfaces from now on,
    /// for frame interpolation, or stops, the twins no longer different.
    pub(crate) fn set_twins(&mut self, twins: bool) {
        if !twins {
            // what waits for them goes first, it may draw into them
            if self.recording {
                self.end_rendering();
            }
            self.twin_draws.clear();
            self.pending_delta = None;
            self.replay_active = None;
            self.replay_batch = None;
            self.replay_placed_pending = None;
            self.reset_all_replay_slots();
            for surface in &mut self.surfaces {
                surface.untwin();
            }
        }
        self.twins = twins;
    }

    /// whether arbitrary-t (> 60 FPS) twin replay mode is active.
    pub(crate) fn replay_mode(&self) -> bool {
        self.replay_mode && self.direct
    }

    /// enables or disables arbitrary-t (> 60 FPS) twin replay mode.
    pub(crate) fn set_replay_mode(&mut self, on: bool) {
        let next = on && self.direct;
        if self.replay_mode == next {
            return;
        }
        if self.recording {
            self.end_rendering();
        }
        self.twin_draws.clear();
        self.pending_delta = None;
        self.replay_active = None;
        self.replay_batch = None;
        self.replay_placed_pending = None;
        self.reset_all_replay_slots();
        for surface in &mut self.surfaces {
            surface.untwin();
        }
        self.replay_mode = next;
    }

    /// untwins a single surface in the currently recording replay slot.
    fn replay_untwin(&mut self, index: usize) {
        if self.replay_mode {
            self.replay_slots[self.replay_build].untwin(index);
        }
    }

    /// whether a texture is rows of a surface with a twin.
    fn reads_twin(&self, texture: &DrawnTexture) -> bool {
        self.texture_source(texture).is_some_and(|(index, _)| self.surfaces[index].twinned)
    }

    /// gives a surface a twin holding what the surface does, before a draw
    /// in between goes into it.
    fn make_twin(&mut self, index: usize) -> Result<(), String> {
        if self.surfaces[index].twinned {
            return Ok(());
        }
        self.begin()?;
        self.end_rendering();
        let (real_width, real_height, width, height, kind) = {
            let s = &self.surfaces[index];
            (s.width * s.scale, s.height * s.scale, s.width * s.twin_scale, s.height * s.twin_scale, s.kind)
        };
        if self.surfaces[index].twin.is_none() {
            let (format, usage, aspect) = surface_image(
                kind,
                self.depth_format,
                self.depth_samples || self.depth_post_fx_sampled,
            );
            let image = self.image(width, height, format, usage, aspect)?;
            self.surfaces[index].twin = Some(image);
        }
        self.mark(Work::Twin, false);
        self.barrier();
        let s = &self.surfaces[index];
        let Some(twin) = &s.twin else { unreachable!("made above") };
        let aspect = match kind {
            Kind::Color(_) => vk::ImageAspectFlags::COLOR,
            Kind::Depth(_) => vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL,
        };
        // ZAKURO_TWIN_CLEAR=0 copies a twin even of an image that is only a
        // clear, a test of what clearing it instead saves
        static TWIN_CLEAR: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let twin_clear = *TWIN_CLEAR.get_or_init(|| std::env::var("ZAKURO_TWIN_CLEAR").map_or(true, |v| v != "0"));
        let cleared_to = s.cleared_to.filter(|&(generation, _)| twin_clear && generation == s.generation).map(|(_, value)| value);
        let range = [vk::ImageSubresourceRange::default().aspect_mask(aspect).level_count(1).layer_count(1)];
        let layers = vk::ImageSubresourceLayers::default().aspect_mask(aspect).layer_count(1);
        let region = [vk::ImageCopy::default()
            .src_subresource(layers)
            .dst_subresource(layers)
            .extent(vk::Extent3D { width, height, depth: 1 })];
        let blit_region = [vk::ImageBlit::default()
            .src_subresource(layers)
            .src_offsets([vk::Offset3D::default(), vk::Offset3D { x: real_width as i32, y: real_height as i32, z: 1 }])
            .dst_subresource(layers)
            .dst_offsets([vk::Offset3D::default(), vk::Offset3D { x: width as i32, y: height as i32, z: 1 }])];
        let blit_filter = match kind {
            Kind::Color(_) => vk::Filter::LINEAR,
            Kind::Depth(_) => vk::Filter::NEAREST,
        };
        // SAFETY: recording, outside rendering, between two images of the
        // same format in the general layout made for transfers (and blits
        // when twin_scale differs); the clear value matches the image's kind
        unsafe {
            self.unfenced = true;
            match (cleared_to, kind) {
                (Some(value), Kind::Color(_)) => {
                    self.device.cmd_clear_color_image(self.commands, twin.image, vk::ImageLayout::GENERAL, &value.color, &range)
                }
                (Some(value), Kind::Depth(_)) => {
                    self.device.cmd_clear_depth_stencil_image(self.commands, twin.image, vk::ImageLayout::GENERAL, &value.depth_stencil, &range)
                }
                (None, _) if (real_width, real_height) == (width, height) => {
                    self.device.cmd_copy_image(self.commands, s.image.image, vk::ImageLayout::GENERAL, twin.image, vk::ImageLayout::GENERAL, &region)
                }
                (None, _) => self.device.cmd_blit_image(
                    self.commands,
                    s.image.image,
                    vk::ImageLayout::GENERAL,
                    twin.image,
                    vk::ImageLayout::GENERAL,
                    &blit_region,
                    blit_filter,
                ),
            }
        }
        self.uploads = true;
        let s = &mut self.surfaces[index];
        s.twinned = true;
        s.twin_changed();
        Ok(())
    }

    /// copies a guest buffer's bytes into its surface.
    fn upload(&mut self, index: usize, bytes: &[u8]) -> Result<(), String> {
        self.end_rendering();
        // what drew into or cleared the surface's image in this batch comes
        // first, the copy can go straight into the image it draws in
        self.barrier();
        self.mark(Work::Upload, false);
        let (width, height, kind, tiled) = {
            let s = &self.surfaces[index];
            (s.width, s.height, s.kind, s.tiled)
        };
        let pixels = (width * height) as u64;
        let image = self.surfaces[index].native.as_ref().unwrap_or(&self.surfaces[index].image).image;
        let extent = vk::Extent3D { width, height, depth: 1 };
        let region = |offset: u64, aspect: vk::ImageAspectFlags| {
            vk::BufferImageCopy::default()
                .buffer_offset(offset)
                .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(aspect).layer_count(1))
                .image_extent(extent)
        };
        match kind {
            Kind::Color(format) => {
                let offset = self.stage(pixels * 4, 16)?;
                let bpp = format.bytes_per_pixel();
                let staging = self.ring(offset, pixels * 4);
                for y in 0..height {
                    for x in 0..width {
                        let at = pixel_offset(tiled, x, y, width, bpp as u32);
                        let rgba = format.decode(&bytes[at..at + bpp]);
                        let out = (((height - 1 - y) * width + x) * 4) as usize;
                        staging[out..out + 4].copy_from_slice(&rgba);
                    }
                }
                let regions = [region(offset, vk::ImageAspectFlags::COLOR)];
                // SAFETY: recording, and the regions lie inside the ring
                unsafe {
                    self.unfenced = true;
                    self.device.cmd_copy_buffer_to_image(self.commands, self.ring.buffer, image, vk::ImageLayout::GENERAL, &regions)
                };
            }
            Kind::Depth(sample) => {
                let mut values = vec![0u32; pixels as usize];
                let mut stencil = vec![0u8; pixels as usize];
                for y in 0..height {
                    for x in 0..width {
                        let at = morton_offset(x, y, width, sample) as usize;
                        let i = ((height - 1 - y) * width + x) as usize;
                        match sample {
                            2 => {
                                let d16 = u16::from_le_bytes([bytes[at], bytes[at + 1]]) as u64;
                                values[i] = ((d16 * 0xFF_FFFF + 0x7FFF) / 0xFFFF) as u32;
                            }
                            3 => values[i] = u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], 0]),
                            _ => {
                                let word = u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
                                values[i] = word & 0xFF_FFFF;
                                stencil[i] = (word >> 24) as u8;
                            }
                        }
                    }
                }
                // a depth buffer with no image at the console's resolution
                // goes straight to its scaled one, scaled here the way a blit
                // up scales, through a buffer of its own when that is more
                // than the ring takes
                let n = if self.surfaces[index].native.is_some() { 1 } else { self.surfaces[index].scale };
                if n > 1 {
                    values = scale_up(&values, width, height, n);
                    stencil = scale_up(&stencil, width, height, n);
                }
                let texels = values.len() as u64;
                let in_ring = n == 1 || (texels * 5 <= RING_PICTURE && self.used + texels * 5 + 16 <= self.ring_flush());
                let (buffer, depths, staging) = if in_ring {
                    (self.ring.buffer, self.stage(texels * 5, 16)?, None)
                } else {
                    let staging = self.buffer(texels * 5, vk::BufferUsageFlags::TRANSFER_SRC, false)?;
                    (staging.buffer, 0, Some(staging))
                };
                let stencils = depths + texels * 4;
                let floats = self.depth_format == FLOAT_DEPTH_FORMAT;
                let out = match &staging {
                    Some(staging) => {
                        // SAFETY: the buffer is mapped for its whole size,
                        // texels * 5 bytes, and the GPU has not seen it yet
                        unsafe { std::slice::from_raw_parts_mut(staging.mapped, (texels * 5) as usize) }
                    }
                    None => self.ring(depths, texels * 5),
                };
                let (words, bytes) = out.split_at_mut((texels * 4) as usize);
                for (word, &value) in words.as_chunks_mut::<4>().0.iter_mut().zip(&values) {
                    *word = if floats { float_depth(value).to_bits() } else { value }.to_le_bytes();
                }
                bytes.copy_from_slice(&stencil);
                let extent = vk::Extent3D { width: width * n, height: height * n, depth: 1 };
                let regions = [region(depths, vk::ImageAspectFlags::DEPTH).image_extent(extent), region(stencils, vk::ImageAspectFlags::STENCIL).image_extent(extent)];
                // SAFETY: as above, the regions lie inside the ring or the
                // buffer made for them
                unsafe {
                    self.unfenced = true;
                    self.device.cmd_copy_buffer_to_image(self.commands, buffer, image, vk::ImageLayout::GENERAL, &regions)
                };
                if let Some(staging) = staging {
                    self.staged.push((self.batch, staging));
                }
            }
        }
        if self.surfaces[index].scale > 1 {
            self.barrier();
            self.blit(index, true);
        }
        self.uploads = true;
        // what memory holds is the same in between
        self.surfaces[index].replaced();
        self.surfaces[index].untwin();
        self.replay_untwin(index);
        Ok(())
    }

    /// records a blit between a scaled surface and its image at the
    /// console's resolution, up or down, taking the nearest pixel either way.
    /// a surface with no such image, a depth buffer on a GPU that can't blit
    /// them, is scaled on the CPU instead, see scale_up and scale_down_depth.
    fn blit(&mut self, index: usize, up: bool) {
        let s = &self.surfaces[index];
        let Some(native) = &s.native else { return };
        let aspect = match s.kind {
            Kind::Color(_) => vk::ImageAspectFlags::COLOR,
            Kind::Depth(_) => vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL,
        };
        let layers = vk::ImageSubresourceLayers::default().aspect_mask(aspect).layer_count(1);
        let corner = |width: u32, height: u32| [vk::Offset3D::default(), vk::Offset3D { x: width as i32, y: height as i32, z: 1 }];
        let small = corner(s.width, s.height);
        let big = corner(s.width * s.scale, s.height * s.scale);
        let (from, to, from_corner, to_corner) =
            if up { (native.image, s.image.image, small, big) } else { (s.image.image, native.image, big, small) };
        let region = [vk::ImageBlit::default()
            .src_subresource(layers)
            .src_offsets(from_corner)
            .dst_subresource(layers)
            .dst_offsets(to_corner)];
        // SAFETY: recording, outside rendering, between two images of the
        // surface's format in the general layout made for transfers
        unsafe {
            self.unfenced = true;
            self.device.cmd_blit_image(
                self.commands,
                from,
                vk::ImageLayout::GENERAL,
                to,
                vk::ImageLayout::GENERAL,
                &region,
                vk::Filter::NEAREST,
            )
        };
    }

    /// the texture's image, uploaded the first time it is drawn with, and
    /// the smallest of its sizes to draw with. a texture pack's picture
    /// takes its place once it has been read.
    fn texture(&mut self, bound: &BoundTexture) -> Result<(vk::ImageView, u32), String> {
        let size = (bound.width, bound.height);
        if let Some(found) = bound.replacement.as_ref().and_then(|material| self.replacement(material, size)) {
            return Ok(found);
        }
        let key = Arc::as_ptr(&bound.texels) as *const u8 as usize;
        if let Some(texture) = self.textures.get_mut(&key) {
            texture.used = self.batch;
            return Ok((texture.image.view, texture.smallest));
        }
        self.mark(Work::Upload, false);
        self.end_rendering();
        let levels = bound.max_level as u32 + 1;
        let image = self.image_levels(
            bound.width,
            bound.height,
            levels,
            COLOR_FORMAT,
            vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::TRANSFER_SRC,
            vk::ImageAspectFlags::COLOR,
        )?;
        let size = bound.texels.len() as u64 * 4;
        let offset = self.stage(size, 16)?;
        let staging = self.ring(offset, size);
        for (out, texel) in staging.as_chunks_mut::<4>().0.iter_mut().zip(bound.texels.iter()) {
            *out = *texel;
        }
        let mut regions = Vec::with_capacity(levels as usize);
        let mut level_offset = offset;
        for level in 0..levels {
            let (w, h) = (bound.width >> level, bound.height >> level);
            regions.push(
                vk::BufferImageCopy::default()
                    .buffer_offset(level_offset)
                    .image_subresource(
                        vk::ImageSubresourceLayers::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .mip_level(level)
                            .layer_count(1),
                    )
                    .image_extent(vk::Extent3D { width: w, height: h, depth: 1 }),
            );
            level_offset += (w as u64) * (h as u64) * 4;
        }
        // SAFETY: recording, the regions lie inside the ring and the image
        unsafe {
            self.unfenced = true;
            self.device.cmd_copy_buffer_to_image(self.commands, self.ring.buffer, image.image, vk::ImageLayout::GENERAL, &regions)
        };
        self.uploads = true;
        let view = image.view;
        let smallest = bound.max_level as u32;
        self.textures.insert(key, Texture { image, _texels: bound.texels.clone(), smallest, used: self.batch });
        Ok((view, smallest))
    }

    /// the image of a texture pack's picture for a texture of size, and
    /// the smallest of its sizes to draw with, uploaded once it has been
    /// read, none until then, the texture drawing as it is meanwhile.
    ///
    /// Never deadlocks behind a count cap or a 7/8 `crowded()` gate: if the
    /// live cache would exceed the effective VRAM budget, oldest off-screen
    /// textures (`used < self.batch` and not pinned in replay tapes) are
    /// evicted on demand first, with GPU-safe deferred destruction for any
    /// texture still referenced by an in-flight batch.
    fn replacement(&mut self, material: &Arc<Material>, size: (u32, u32)) -> Option<(vk::ImageView, u32)> {
        let (hash, batch) = (material.hash(), self.batch);
        if let Some(replaced) = self.replaced.get_mut(&hash) {
            replaced.used = batch;
            return Some((replaced.image.view, replaced.smallest(size)));
        }
        if batch < self.replacing_from {
            return None;
        }
        // read meanwhile, uploaded in a batch with room for it
        self.waiting.entry(hash).or_insert_with(|| (material.clone(), batch)).1 = batch;
        // as fine as the GPU draws the largest textures, 1024 texels across
        let kept = (1024 * self.scale).next_power_of_two().max(4096).min(self.max_image_size);
        let picture = material.picture(kept)?;
        let bytes = picture.texels.len() as u64;
        let (width, height) = (picture.width, picture.height);
        if width > self.max_image_size || height > self.max_image_size || bytes > self.replaced_budget {
            log::warn!("a texture pack picture, {width}x{height}, is more than the GPU takes");
            material.refuse();
            self.waiting.remove(&hash);
            return None;
        }
        let (spent, uploaded) = self.replacing;
        if spent >= REPLACING_TIME || uploaded >= REPLACING_BYTES {
            return None;
        }

        // Check effective VRAM budget and evict oldest off-screen textures on
        // demand before ever refusing a needed on-screen texture.
        let mut effective_budget = self.effective_replaced_budget();
        if self.replaced_bytes + bytes > effective_budget
            || self.replaced_slabs.vk_allocation_count() >= self.replaced_max_allocs
        {
            let _ = self.retire_finished();
            self.drain_retired_replaced();
            effective_budget = self.refresh_replaced_budget();
            if self.replaced_bytes + bytes > effective_budget {
                let target = effective_budget.saturating_sub(bytes);
                self.evict_replaced_to_budget(target);
            }
            if self.replaced_bytes + bytes > effective_budget {
                // Every remaining cached texture is live in the current batch
                // (or pinned in an active replay tape) and cannot be evicted yet.
                return None;
            }
            if self.replaced_slabs.vk_allocation_count() >= self.replaced_max_allocs
                && bytes > SLAB_SIZE
            {
                return None;
            }
        }

        let start = std::time::Instant::now();
        let image = self.upload_picture(&picture);
        self.replacing = (spent + start.elapsed(), uploaded + bytes);
        match image {
            Ok(image) => {
                // the GPU's copy is the one kept, read again should it go
                material.release();
                self.waiting.remove(&hash);
                let accounted_bytes = image.alloc.size.max(bytes);
                self.replaced_bytes += accounted_bytes;
                let view = image.view;
                let replaced = Replaced {
                    image,
                    bytes: accounted_bytes,
                    used: batch,
                    width,
                    height,
                    levels: picture.levels.len() as u32,
                };
                let found = (view, replaced.smallest(size));
                self.replaced_by_view.insert(view, hash);
                self.replaced.insert(hash, replaced);
                Some(found)
            }
            Err(error) => {
                // Recover proactively from GPU OOM / WDDM VRAM pressure instead
                // of looping on failure with a full cache.
                log::warn!("a texture pack picture ({width}x{height}) can't go on the GPU yet, {error}");
                self.recover_from_picture_oom(bytes);
                None
            }
        }
    }

    /// Acquires a reusable (or overflow one-shot) host-visible staging buffer
    /// for a >`RING_PICTURE` HD texture upload and copies `texels` into it.
    fn acquire_picture_staging(&mut self, size: u64, texels: &[u8]) -> Result<Result<usize, Buffer>, String> {
        let has_ready = self.picture_staging.iter().any(|&(last, _)| self.batch_completed(last));
        if !has_ready && !self.in_flight.is_empty() {
            let _ = self.retire_finished();
        }
        // Prefer the smallest completed reusable buffer that already fits `size`.
        if let Some(idx) = self
            .picture_staging
            .iter()
            .enumerate()
            .filter(|(_, &(last, ref buf))| self.batch_completed(last) && buf.size >= size)
            .min_by_key(|(_, (_, buf))| buf.size)
            .map(|(idx, _)| idx)
        {
            let mapped = self.picture_staging[idx].1.mapped;
            // SAFETY: buffer is host-visible, mapped for at least `size` bytes,
            // and `batch_completed(last)` guarantees the GPU is done reading it.
            unsafe { std::ptr::copy_nonoverlapping(texels.as_ptr(), mapped, texels.len()) };
            return Ok(Ok(idx));
        }
        // Otherwise grow an idle reusable buffer (freeing the smaller one first
        // to keep peak host-visible memory low).
        if let Some(idx) = self
            .picture_staging
            .iter()
            .position(|&(last, _)| self.batch_completed(last))
        {
            let (_, old) = self.picture_staging.swap_remove(idx);
            self.destroy_buffer(&old);
            let alloc_size = size.div_ceil(4 << 20) * (4 << 20);
            let buf = self.buffer(alloc_size, vk::BufferUsageFlags::TRANSFER_SRC, false)?;
            // SAFETY: newly allocated buffer mapped for `alloc_size >= texels.len()`.
            unsafe { std::ptr::copy_nonoverlapping(texels.as_ptr(), buf.mapped, texels.len()) };
            let new_idx = self.picture_staging.len();
            self.picture_staging.push((self.batch, buf));
            return Ok(Ok(new_idx));
        }
        // Allocate a fresh reusable buffer up to the small cap; beyond that,
        // fall back to a one-shot buffer freed as soon as this batch completes.
        if self.picture_staging.len() < MAX_REUSABLE_PICTURE_STAGING {
            let alloc_size = size.div_ceil(4 << 20) * (4 << 20);
            let buf = self.buffer(alloc_size, vk::BufferUsageFlags::TRANSFER_SRC, false)?;
            // SAFETY: newly allocated buffer mapped for `alloc_size >= texels.len()`.
            unsafe { std::ptr::copy_nonoverlapping(texels.as_ptr(), buf.mapped, texels.len()) };
            let new_idx = self.picture_staging.len();
            self.picture_staging.push((self.batch, buf));
            return Ok(Ok(new_idx));
        }
        let one_shot = self.buffer(size, vk::BufferUsageFlags::TRANSFER_SRC, false)?;
        // SAFETY: newly allocated buffer mapped for `size == texels.len()`.
        unsafe { std::ptr::copy_nonoverlapping(texels.as_ptr(), one_shot.mapped, texels.len()) };
        Ok(Err(one_shot))
    }

    /// uploads a picture and its smaller sizes into a slab-backed (or oversized
    /// dedicated) device-local image, staging through the ring when there is
    /// room and reusing a growable staging buffer for larger pictures.
    fn upload_picture(&mut self, picture: &crate::pack::Picture) -> Result<ReplacedImage, String> {
        let (width, height) = (picture.width, picture.height);
        self.begin()?;
        self.mark(Work::Upload, false);
        self.end_rendering();
        let size = picture.texels.len() as u64;
        let levels = picture.levels.len() as u32;
        let image = self.create_replaced_image(width, height, levels)?;

        enum StagingSource {
            Ring(u64),
            Reusable(usize),
            OneShot(Buffer),
        }
        let staging = if size <= RING_PICTURE && self.used.next_multiple_of(16) + size <= self.ring_flush() {
            match self.stage(size, 16) {
                Ok(offset) => {
                    self.ring(offset, size).copy_from_slice(&picture.texels);
                    StagingSource::Ring(offset)
                }
                Err(error) => {
                    self.destroy_replaced_image(image);
                    return Err(error);
                }
            }
        } else {
            match self.acquire_picture_staging(size, &picture.texels) {
                Ok(Ok(idx)) => StagingSource::Reusable(idx),
                Ok(Err(buf)) => StagingSource::OneShot(buf),
                Err(error) => {
                    self.destroy_replaced_image(image);
                    return Err(error);
                }
            }
        };

        let (source, start) = match &staging {
            StagingSource::Ring(offset) => (self.ring.buffer, *offset),
            StagingSource::Reusable(idx) => (self.picture_staging[*idx].1.buffer, 0),
            StagingSource::OneShot(buf) => (buf.buffer, 0),
        };
        let range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .level_count(levels)
            .layer_count(1);
        let barrier = [vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::NONE)
            .dst_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
            .dst_access_mask(vk::AccessFlags2::MEMORY_READ | vk::AccessFlags2::MEMORY_WRITE)
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::GENERAL)
            .image(image.image)
            .subresource_range(range)];
        let regions: Vec<vk::BufferImageCopy> = picture
            .levels
            .iter()
            .enumerate()
            .map(|(index, level)| {
                vk::BufferImageCopy::default()
                    .buffer_offset(start + level.offset as u64)
                    .image_subresource(
                        vk::ImageSubresourceLayers::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .mip_level(index as u32)
                            .layer_count(1),
                    )
                    .image_extent(vk::Extent3D { width: level.width, height: level.height, depth: 1 })
            })
            .collect();
        // SAFETY: recording, outside rendering; the barrier transitions `image`
        // into GENERAL before copying, and all regions lie within buffer/image.
        unsafe {
            self.cmd_pipeline_barrier2(&vk::DependencyInfo::default().image_memory_barriers(&barrier));
            self.unfenced = true;
            self.device
                .cmd_copy_buffer_to_image(self.commands, source, image.image, vk::ImageLayout::GENERAL, &regions);
        }
        self.uploads = true;
        match staging {
            StagingSource::Ring(_) => {}
            StagingSource::Reusable(idx) => {
                self.picture_staging[idx].0 = self.batch;
            }
            StagingSource::OneShot(buf) => {
                self.staged.push((self.batch, buf));
            }
        }
        Ok(image)
    }

    fn destroy_buffer(&self, buffer: &Buffer) {
        // SAFETY: only called once the GPU is done with the buffer
        unsafe {
            self.device.destroy_buffer(buffer.buffer, None);
            self.device.free_memory(buffer.memory, None);
        }
    }

    /// a sampler for a unit, which goes between an image's sizes down to
    /// smallest, as guest mipmaps and texture pack pictures have them.
    fn sampler(&mut self, filters: u8, s: Wrap, t: Wrap, smallest: u32, lod_bias: i16) -> Result<vk::Sampler, String> {
        let (mag, min, mip) = (filters & 1 != 0, filters & 2 != 0, filters & 4 != 0);
        // Apply anisotropic filtering only to mipmapped linear-minified 3D textures so
        // 2D UI quads, fonts, and nearest sprites never sample neighboring atlas texels.
        let eff_aniso = if self.anisotropy > 1 && smallest > 0 && min && self.max_anisotropy > 1.0 {
            (self.anisotropy as f32).min(self.max_anisotropy)
        } else {
            1.0
        };
        let aniso_key = eff_aniso.round() as u8;
        if let Some(&sampler) = self.samplers.get(&(filters, s, t, smallest, lod_bias, aniso_key)) {
            return Ok(sampler);
        }
        // the border is the shader's to draw, past the edge it clamps
        let mode = |wrap: Wrap| match wrap {
            Wrap::Repeat => vk::SamplerAddressMode::REPEAT,
            Wrap::MirroredRepeat => vk::SamplerAddressMode::MIRRORED_REPEAT,
            _ => vk::SamplerAddressMode::CLAMP_TO_EDGE,
        };
        let filter = |linear: bool| if linear { vk::Filter::LINEAR } else { vk::Filter::NEAREST };
        let between = if smallest > 0 && (min || mip) { vk::SamplerMipmapMode::LINEAR } else { vk::SamplerMipmapMode::NEAREST };
        let mut bias = if smallest > 0 { lod_bias as f32 / 256.0 } else { 0.0 };
        // test switches: ZAKURO_MIP_BIAS=<float> overrides the bias,
        // ZAKURO_NO_MIPS=1 samples only the full picture
        static MIP_BIAS: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
        static NO_MIPS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if let Some(value) = *MIP_BIAS.get_or_init(|| std::env::var("ZAKURO_MIP_BIAS").ok().and_then(|v| v.parse::<f32>().ok())) {
            bias = value;
        }
        let smallest_lod = if *NO_MIPS.get_or_init(|| std::env::var_os("ZAKURO_NO_MIPS").is_some()) { 0 } else { smallest };
        let mut info = vk::SamplerCreateInfo::default()
            .mag_filter(filter(mag))
            .min_filter(filter(min))
            .mipmap_mode(between)
            .mip_lod_bias(bias)
            .address_mode_u(mode(s))
            .address_mode_v(mode(t))
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .max_lod(smallest_lod as f32);
        if eff_aniso > 1.0 {
            info = info.anisotropy_enable(true).max_anisotropy(eff_aniso);
        }
        // SAFETY: plain object creation on our device
        let sampler = unsafe { self.device.create_sampler(&info, None) }.map_err(vk_error("create a sampler"))?;
        self.samplers.insert((filters, s, t, smallest, lod_bias, aniso_key), sampler);
        Ok(sampler)
    }

    /// where the batch holds the current lighting tables.
    fn tables(&mut self, tables: &Tables, procedural: &proctex::Tables, fog: &fog::Table) -> Result<u64, String> {
        let generation = (tables.generation(), procedural.generation(), fog.generation());
        if let Some((staged, offset)) = self.tables {
            if staged == generation {
                return Ok(offset);
            }
        }
        let offset = self.stage(TABLES_SIZE, self.storage_alignment)?;
        let staging = self.ring(offset, TABLES_SIZE);
        let (colors, steps) = procedural.colors();
        // a plain loop over each, which goes as fast as copying, a chain of
        // flattened iterators took a quarter of a frame
        let parts = [
            tables.entries().as_flattened().as_flattened(),
            procedural.maps().as_flattened().as_flattened(),
            colors.as_flattened(),
            steps.as_flattened(),
            fog.entries().as_flattened(),
        ];
        let mut out = staging.as_chunks_mut::<4>().0;
        for part in parts {
            let (here, rest) = out.split_at_mut(part.len());
            for (bytes, value) in here.iter_mut().zip(part) {
                *bytes = value.to_le_bytes();
            }
            out = rest;
        }
        self.tables = Some((generation, offset));
        Ok(offset)
    }

    fn pipeline(&mut self, key: PipelineKey) -> Result<vk::Pipeline, String> {
        if let Some(&pipeline) = self.pipelines.get(&key) {
            return Ok(pipeline);
        }
        let modules = [self.vertex_module(key.vertex), fragment_module(self.fragment_modules(), &key)];
        let started = std::time::Instant::now();
        let pipeline = build_pipeline(
            &self.device,
            self.pipeline_cache,
            self.layout,
            modules,
            self.tess_shaders,
            &key,
            vk::PipelineCreateFlags::empty(),
            self.dynamic,
            self.depth_format,
            self.libraries.as_deref(),
        )?;
        // one that takes long holds the frame up, which the player feels
        let took = started.elapsed().as_secs_f64() * 1000.0;
        let level = if took >= 2.0 { log::Level::Warn } else { log::Level::Debug };
        log::log!(target: "zakuro_gpu::pipelines", level, "compiled pipeline {} on the draw in {took:.1} ms", self.pipelines.len() + 1);
        self.pipelines.insert(key, pipeline);
        self.pipeline_cache_dirty = true;
        self.remember(key);
        Ok(pipeline)
    }

    /// notes a pipeline the title used for the list kept beside the cache,
    /// handing its bytes to the compiler threads to write out when idle.
    fn remember(&mut self, key: PipelineKey) {
        let keepable = match key.vertex {
            VertexStage::Translated(module) => self.program_of.contains_key(&module),
            _ => true,
        };
        if !keepable || !self.known_keys.insert(key) {
            return;
        }
        let Some(kept) = self.kept_pipelines.as_deref() else { return };
        match key.vertex {
            VertexStage::Translated(module) => {
                let Some(program) = self.program_of.get(&module) else { return };
                let mut record = [0u8; KEY_BYTES + PROGRAM_KEY_BYTES];
                record[..KEY_BYTES].copy_from_slice(&key_bytes_as(&key, 2));
                record[KEY_BYTES..].copy_from_slice(&program_key_bytes(program));
                if !self.compiler.remember(&[], &record) {
                    flush_keys(kept, &[], &record);
                }
            }
            _ => {
                if let Some(bytes) = key_bytes(&key) {
                    if !self.compiler.remember(&bytes, &[]) {
                        flush_keys(kept, &bytes, &[]);
                    }
                }
            }
        }
    }

    /// the pipeline for a key when the cache on disk has it, made without
    /// compiling anything.
    fn cached(&mut self, key: PipelineKey) -> Option<vk::Pipeline> {
        if !self.cache_control {
            return None;
        }
        let modules = [self.vertex_module(key.vertex), fragment_module(self.fragment_modules(), &key)];
        let started = std::time::Instant::now();
        let flags = vk::PipelineCreateFlags::FAIL_ON_PIPELINE_COMPILE_REQUIRED;
        let libraries = self.libraries.as_deref();
        let pipeline = build_pipeline(&self.device, self.pipeline_cache, self.layout, modules, self.tess_shaders, &key, flags, self.dynamic, self.depth_format, libraries);
        let Ok(pipeline) = pipeline else {
            // a driver should turn it down at once, one that takes long holds the frame up
            let took = started.elapsed().as_secs_f64() * 1000.0;
            if took >= 2.0 {
                log::warn!(target: "zakuro_gpu::pipelines", "asking the cache for a pipeline it lacked took {took:.1} ms");
                if self.libraries.is_none() {
                    self.slow_cache_misses = self.slow_cache_misses.saturating_add(1);
                    if self.slow_cache_misses >= 2 {
                        self.cache_control = false;
                        log::info!(
                            target: "zakuro_gpu::pipelines",
                            "disabling synchronous pipeline cache-only lookups after slow misses ({took:.1} ms); compiling asynchronously"
                        );
                    }
                }
            }
            return None;
        };
        let took = started.elapsed().as_secs_f64() * 1000.0;
        if took >= 2.0 {
            log::warn!(
                target: "zakuro_gpu::pipelines",
                "took pipeline {} from the cache in {took:.1} ms",
                self.pipelines.len() + 1,
            );
            if self.libraries.is_none() {
                self.slow_cache_misses = self.slow_cache_misses.saturating_add(1);
                if self.slow_cache_misses >= 2 {
                    self.cache_control = false;
                    log::info!(
                        target: "zakuro_gpu::pipelines",
                        "disabling synchronous pipeline cache-only lookups after slow hits ({took:.1} ms); compiling asynchronously"
                    );
                }
            }
        } else {
            log::debug!(
                target: "zakuro_gpu::pipelines",
                "took pipeline {} from the cache in {took:.1} ms",
                self.pipelines.len() + 1,
            );
        }
        if let Some((since, _)) = self.stand_ins.remove(&key) {
            log::info!(target: "zakuro_gpu::pipelines", "generic stand-in ends: its pipeline came after {:.0} ms", since.elapsed().as_secs_f64() * 1000.0);
        }
        self.pipelines.insert(key, pipeline);
        self.remember(key);
        Some(pipeline)
    }

    /// the pipeline a draw goes through. until the one made for its key is
    /// ready the compiler makes it, and the draw goes through one that
    /// draws the same, the interpreter's with the same fragment stages when
    /// there is one, or else the generic fragment shader's, made right away
    /// once per blend function and the like. a program still being
    /// translated does not have its interpreted pipeline asked for, it
    /// would not be used for long.
    /// the pipeline for a key and no other, asked of the compiler the first
    /// time, an error until it is made.
    fn exact_pipeline(&mut self, key: PipelineKey) -> Result<vk::Pipeline, String> {
        if let Some(&pipeline) = self.pipelines.get(&key) {
            return Ok(pipeline);
        }
        if self.libraries.is_some() {
            if let Some(pipeline) = self.cached(key) {
                return Ok(pipeline);
            }
        }
        if self.compiler.asked.insert(key) {
            if self.libraries.is_none() {
                if let Some(pipeline) = self.cached(key) {
                    return Ok(pipeline);
                }
            }
            self.hand(Job::Compile(key, self.vertex_module(key.vertex), false));
            if let Some(&pipeline) = self.pipelines.get(&key) {
                return Ok(pipeline);
            }
        }
        Err(GEOMETRY_NOT_READY.to_owned())
    }

    fn pipeline_for(&mut self, key: PipelineKey, translating: bool) -> Result<(vk::Pipeline, bool), String> {
        let is_translated = matches!(key.vertex, VertexStage::Translated(_));
        let vertex = match key.vertex {
            VertexStage::Placed => VertexStage::Placed,
            _ => VertexStage::Interpreted,
        };
        let generic = PipelineKey { vertex, tess: false, fragment: generic(&key.fragment), ..key };
        if self.generic {
            return Ok((self.pipeline(generic)?, false));
        }
        if let Some((last, pipeline)) = self.last_pipeline {
            if last == key {
                return Ok((pipeline, is_translated));
            }
        }
        if let Some(&pipeline) = self.pipelines.get(&key) {
            self.last_pipeline = Some((key, pipeline));
            return Ok((pipeline, is_translated));
        }
        if !translating && self.libraries.is_some() {
            if let Some(pipeline) = self.cached(key) {
                self.last_pipeline = Some((key, pipeline));
                return Ok((pipeline, is_translated));
            }
        }
        if !translating && !self.compiler.asked.contains(&key) {
            log_lit(&key);
        }
        if !translating && self.compiler.asked.insert(key) {
            if self.libraries.is_none() {
                if let Some(pipeline) = self.cached(key) {
                    self.last_pipeline = Some((key, pipeline));
                    return Ok((pipeline, is_translated));
                }
            }
            // made right here when waiting for it
            self.hand(Job::Compile(key, self.vertex_module(key.vertex), false));
            if let Some(&pipeline) = self.pipelines.get(&key) {
                self.last_pipeline = Some((key, pipeline));
                return Ok((pipeline, is_translated));
            }
        }
        // meanwhile, or for good when the driver turned it down
        if let VertexStage::Translated(_) = key.vertex {
            let interpreted = PipelineKey { vertex: VertexStage::Interpreted, tess: false, ..key };
            if self.waits || self.pipelines.contains_key(&interpreted) {
                return Ok((self.pipeline(interpreted)?, false));
            }
            if self.libraries.is_some() {
                if let Some(pipeline) = self.cached(interpreted) {
                    return Ok((pipeline, false));
                }
            }
        }
        // the one without the lighting's constants, the uniforms giving
        // the lighting, made before those constants were, which draws the
        // same and far faster than the generic shader
        if key.fragment[30] != 0 || key.fragment[31] != 0 {
            let mut fragment = key.fragment;
            fragment[30] = 0;
            fragment[31] = 0;
            for vertex in [key.vertex, VertexStage::Interpreted] {
                let unspecialized = PipelineKey { vertex, fragment, ..key };
                let unspec_translated = matches!(vertex, VertexStage::Translated(_));
                if let Some(&pipeline) = self.pipelines.get(&unspecialized) {
                    crate::stats::fell_back(crate::stats::FALL_UNSPECIALIZED);
                    return Ok((pipeline, unspec_translated));
                }
                if self.libraries.is_some() {
                    if let Some(pipeline) = self.cached(unspecialized) {
                        crate::stats::fell_back(crate::stats::FALL_UNSPECIALIZED);
                        return Ok((pipeline, unspec_translated));
                    }
                }
            }
        }
        crate::stats::fell_back(crate::stats::FALL_GENERIC);
        self.note_stand_in(key, translating);
        Ok((self.pipeline(generic)?, false))
    }

    /// a draw drawn through the generic pipeline in place of key: told the
    /// first time, and again if it is still so two seconds on.
    fn note_stand_in(&mut self, key: PipelineKey, translating: bool) {
        let asked = self.compiler.asked.contains(&key);
        let vertex = match key.vertex {
            VertexStage::Placed => "placed",
            VertexStage::Interpreted => "interpreted",
            VertexStage::Translated(_) => "translated",
        };
        let outstanding = self.compiler.outstanding;
        let now = std::time::Instant::now();
        match self.stand_ins.entry(key) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert((now, false));
                log::info!(
                    target: "zakuro_gpu::pipelines",
                    "generic stand-in begins: {vertex} vertex stage, asked {asked}, translating {translating}, {outstanding} jobs outstanding, lit {}",
                    key.fragment[30] != 0
                );
            }
            std::collections::hash_map::Entry::Occupied(mut entry) => {
                let (since, told) = entry.get_mut();
                if !*told && since.elapsed().as_secs() >= 2 {
                    *told = true;
                    log::info!(
                        target: "zakuro_gpu::pipelines",
                        "generic stand-in still on after {:.1} s: {vertex} vertex stage, asked {asked}, translating {translating}, {outstanding} jobs outstanding",
                        since.elapsed().as_secs_f64()
                    );
                }
            }
        }
    }

    /// raster.frag leaving depth to the rasterizer, and working it out.
    fn fragment_modules(&self) -> [vk::ShaderModule; 2] {
        [self.fragment_shader, self.depth_fragment_shader]
    }

    /// the module a vertex stage runs.
    fn vertex_module(&self, vertex: VertexStage) -> vk::ShaderModule {
        match vertex {
            VertexStage::Placed => self.vertex_shader,
            VertexStage::Interpreted => self.shade_shader,
            VertexStage::Translated(module) => module,
        }
    }

    /// a memory fill wrote bytes at addr, a pattern of up to four bytes over
    /// and over. a surface it covered with one value is cleared to it on the
    /// GPU as well, rather than uploaded again the next time it is drawn
    /// into.
    pub(crate) fn filled(&mut self, addr: u32, bytes: &[u8]) -> Result<(), String> {
        let end = addr as u64 + bytes.len() as u64;
        for index in 0..self.surfaces.len() {
            let surface = &self.surfaces[index];
            let size = surface.size() as usize;
            if let Some(rows) = rows_filled(surface, addr, bytes.len() as u32) {
                // whole rows of tiles of it, cleared on the GPU, the rest of
                // what it drew stays there
                let row = surface.row_bytes() as usize;
                let at = (surface.addr as usize + rows.0 as usize * row) - addr as usize;
                let filled = &bytes[at..at + (rows.1 - rows.0) as usize * row];
                let bpp = surface.kind.bytes() as usize;
                if filled.iter().enumerate().take(12).all(|(i, &b)| b == filled[i % bpp]) {
                    let pixel = filled[..bpp].to_vec();
                    self.clear_rows(index, rows, &pixel)?;
                    let surface = &mut self.surfaces[index];
                    surface.keep_rows(rows.0 as usize * row..rows.1 as usize * row, &pixel);
                    // memory holds those rows as the image does now, what
                    // the GPU drew that has not come down is the rest. a
                    // buffer of another shape drawn over the filled rows
                    // does not have this one written back first, Inazuma
                    // Eleven GO draws both screens through one every frame
                    let left = surface.dirty.and_then(|dirty| without(dirty, rows));
                    if left != surface.dirty {
                        surface.dirty = left;
                        // the next draw guards what it draws again
                        surface.guarded = None;
                        surface.write_guarded = None;
                    }
                    if left.is_none() {
                        // nothing it drew is left to come down around them
                        surface.stale = None;
                    }
                    if left.is_some() {
                        surface.cleared = Some(surface.cleared.map_or(rows, |(from, to)| (from.min(rows.0), to.max(rows.1))));
                    }
                    surface.replaced();
                } else {
                    self.surfaces[index].checked = false;
                }
                continue;
            }
            if surface.addr < addr || surface.addr as u64 + size as u64 > end {
                continue;
            }
            let offset = (surface.addr - addr) as usize;
            let filled = &bytes[offset..offset + size];
            let bpp = surface.kind.bytes() as usize;
            // a pattern that does not line up with the pixels leaves them
            // different from each other, and uploading handles that, what
            // the GPU drew is gone
            if !filled.iter().enumerate().take(12).all(|(i, &b)| b == filled[i % bpp]) {
                let surface = &mut self.surfaces[index];
                // the image is not what memory holds, even when the fill left
                // memory as the shadow had it, which is the same in between
                surface.untwin();
                surface.shadow.clear();
                surface.pixel = None;
                surface.dirty = None;
                surface.guarded = None;
                surface.write_guarded = None;
                surface.cleared = None;
                surface.stale = None;
                surface.checked = false;
                self.replay_untwin(index);
                continue;
            }
            let pixel = filled[..bpp].to_vec();
            let (image, kind) = (surface.image.image, surface.kind);
            self.begin()?;
            self.mark(Work::Clear, false);
            self.end_rendering();
            // SAFETY: recording, outside rendering, on an image in the
            // general layout that allows transfers into it
            let cleared_to;
            unsafe {
                match kind {
                    Kind::Color(format) => {
                        let rgba = format.decode(&pixel);
                        let color = vk::ClearColorValue { float32: rgba.map(|c| c as f32 / 255.0) };
                        cleared_to = vk::ClearValue { color };
                        let range = [vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .level_count(1)
                            .layer_count(1)];
                        self.unfenced = true;
                        self.device.cmd_clear_color_image(self.commands, image, vk::ImageLayout::GENERAL, &color, &range);
                    }
                    Kind::Depth(sample) => {
                        let (depth, stencil) = match sample {
                            2 => {
                                let d16 = u16::from_le_bytes([pixel[0], pixel[1]]) as u64;
                                (((d16 * 0xFF_FFFF + 0x7FFF) / 0xFFFF) as u32, 0)
                            }
                            3 => (u32::from_le_bytes([pixel[0], pixel[1], pixel[2], 0]), 0),
                            _ => (u32::from_le_bytes([pixel[0], pixel[1], pixel[2], 0]), pixel[3] as u32),
                        };
                        let value = vk::ClearDepthStencilValue { depth: float_depth(depth), stencil };
                        cleared_to = vk::ClearValue { depth_stencil: value };
                        let range = [vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL)
                            .level_count(1)
                            .layer_count(1)];
                        self.unfenced = true;
                        self.device.cmd_clear_depth_stencil_image(self.commands, image, vk::ImageLayout::GENERAL, &value, &range);
                    }
                }
            }
            self.uploads = true;
            let surface = &mut self.surfaces[index];
            // the pixel stands in for the bytes rather than a copy of them,
            // and is all of it in between too
            surface.untwin();
            surface.keep_pixel(&pixel);
            surface.dirty = None;
            surface.guarded = None;
            surface.write_guarded = None;
            surface.cleared = None;
            surface.stale = None;
            surface.checked = cfg!(target_os = "horizon");
            surface.replaced();
            surface.cleared_to = Some((surface.generation, cleared_to));
            surface.depth_3d_draws = 0;
            surface.post_fx_applied = false;
            if matches!(kind, Kind::Depth(_)) {
                // SAFETY: `cleared_to` was constructed with `depth_stencil` for `Kind::Depth`.
                surface.depth_clear_value = unsafe { cleared_to.depth_stencil.depth };
            }
            if cfg!(target_os = "horizon") {
                self.checked_epoch += 1;
            }
            self.replay_untwin(index);
        }
        Ok(())
    }

    /// makes sure guest memory holds what the GPU drew over a range, before
    /// something reads it.
    pub(crate) fn prepare_read<M: GpuMemory>(&mut self, memory: &mut M, addr: u32, len: u32) -> Result<(), String> {
        if self.surfaces.iter().any(|s| s.dirty_overlaps(addr, len)) {
            self.sync(memory, addr, len)?;
        }
        Ok(())
    }

    /// a fill is about to write a range, whatever the GPU drew over the part
    /// of a buffer it leaves alone has to come down first.
    pub(crate) fn before_fill<M: GpuMemory>(&mut self, memory: &mut M, addr: u32, len: u32, width: u32) -> Result<(), String> {
        let end = addr as u64 + len as u64;
        // whole rows of tiles get cleared on the GPU, when the pattern lines
        // up with the pixels
        let cleared = |s: &Surface| s.kind.bytes().is_multiple_of(width) && rows_filled(s, addr, len).is_some();
        let partial: Vec<usize> = (0..self.surfaces.len())
            .filter(|&i| {
                let s = &self.surfaces[i];
                s.dirty_overlaps(addr, len) && (s.addr < addr || s.addr as u64 + s.size() as u64 > end) && !cleared(s)
            })
            .collect();
        // rather than coming down now, which waits for the GPU, what it
        // drew past the fill can come down when something needs it. Inazuma
        // Eleven GO clears a depth buffer over the start of another every
        // frame, which it clears whole before drawing into it again
        let written: Vec<usize> = partial.into_iter().filter(|&i| !self.surfaces[i].supersede(addr, len)).collect();
        if !written.is_empty() {
            crate::stats::write_back(crate::stats::BACK_FILL, written.len());
            self.write_back(memory, written)?;
        }
        Ok(())
    }

    /// copies the vertices the CPU shaded and placed into the batch, with
    /// the target's pixels as clip space and w kept for perspective, then
    /// the indices of the triangles, and says where both start.
    fn pack_placed_vertices(
        vertices: &[Screen],
        (width, height): (f32, f32),
        depth_map: DepthMap,
        flip: u8,
        out: &mut Vec<[f32; 24]>,
    ) {
        out.clear();
        let (inv_width_2, inv_height_2) = (2.0 / width, 2.0 / height);
        out.extend(vertices.iter().map(|v| {
            let depth = v.z * depth_map.scale + depth_map.offset;
            let w = 1.0 / v.inv_w;
            let clip_z = if depth_map.w_buffer { -v.z * w } else { depth * w };
            [
                (v.x * inv_width_2 - 1.0) * w, (v.y * inv_height_2 - 1.0) * w, clip_z, w,
                v.color[0], v.color[1], v.color[2], v.color[3],
                v.texcoords[0][0], if flip & 1 != 0 { 1.0 - v.texcoords[0][1] } else { v.texcoords[0][1] },
                v.texcoords[1][0], if flip & 2 != 0 { 1.0 - v.texcoords[1][1] } else { v.texcoords[1][1] },
                v.texcoords[2][0], if flip & 4 != 0 { 1.0 - v.texcoords[2][1] } else { v.texcoords[2][1] },
                depth, v.texcoord0_w,
                v.quaternion[0], v.quaternion[1], v.quaternion[2], v.quaternion[3],
                v.view[0], v.view[1], v.view[2], 0.0,
            ]
        }));
    }

    fn place(&mut self, vertices: &[Screen], indices: &[u32], (width, height): (f32, f32), depth_map: DepthMap) -> Result<(u64, u64), String> {
        let index_bytes = (indices.len() * 4) as u64;
        let index_offset = self.stage(index_bytes, 4)?;
        let staging = self.ring(index_offset, index_bytes);
        unsafe {
            std::ptr::copy_nonoverlapping(indices.as_ptr() as *const u8, staging.as_mut_ptr(), index_bytes as usize);
        }
        let vertex_bytes = (vertices.len() * VERTEX_SIZE) as u64;
        let vertex_offset = self.stage(vertex_bytes, 16)?;
        // a pixel whose center sits exactly on an edge goes to the triangle
        // on its right, or above it for a flat edge, on the PICA, and in
        // Vulkan to the one on its right or further down the image, so the
        // images run bottom up
        // made in memory the CPU caches, and copied to the staging buffer in
        // one go: that memory is not cached, and a store of each float to
        // it costs far more than the vertex's making
        let mut made = std::mem::take(&mut self.vertex_scratch);
        let flip = std::mem::take(&mut self.flip_v);
        Self::pack_placed_vertices(vertices, (width, height), depth_map, flip, &mut made);
        let staging = self.ring(vertex_offset, vertex_bytes);
        // SAFETY: the staging buffer was sized for these vertices
        unsafe {
            std::ptr::copy_nonoverlapping(made.as_ptr() as *const u8, staging.as_mut_ptr(), vertex_bytes as usize);
        }
        self.vertex_scratch = made;
        Ok((vertex_offset, index_offset))
    }

    /// whether programs get translated, for comparing the two, and whether
    /// draws wait for that.
    #[cfg(test)]
    pub(super) fn set_translates(&mut self, translates: bool, waits: bool) {
        self.translates = translates;
        self.waits = waits;
    }

    /// whether draws always go through the generic fragment shader.
    #[cfg(test)]
    pub(super) fn set_generic(&mut self, generic: bool) {
        self.generic = generic;
    }

    /// whether the device does logic ops, without which draws leave them out.
    #[cfg(test)]
    pub(super) fn logic_ops(&self) -> bool {
        self.logic_ops
    }

    /// the programs that run translated so far.
    #[cfg(test)]
    pub(super) fn translations(&self) -> usize {
        self.translated.values().filter(|translation| matches!(translation, Translation::Done(_))).count()
    }

    /// the pipelines made for translated programs so far.
    #[cfg(test)]
    pub(super) fn translated_pipelines(&self) -> usize {
        self.pipelines.keys().filter(|key| matches!(key.vertex, VertexStage::Translated(_))).count()
    }

    /// the stage a draw's program runs in, and whether it is still being
    /// translated. the first time it is seen the compiler starts translating
    /// it, and it is interpreted until that is done, and for good if it
    /// cannot be.
    fn vertex_stage(&mut self, shading: &Shading) -> (VertexStage, bool) {
        if !self.translates {
            return (VertexStage::Interpreted, false);
        }
        let unit = shading.unit;
        if let Some(geometry) = &shading.geometry {
            return match self.geometry_translation(unit, geometry, shading.semantics) {
                Translation::Done(module) => (VertexStage::Translated(module), false),
                _ => (VertexStage::Interpreted, true),
            };
        }
        let key = (unit.fingerprint(), unit.entry_point, shading.semantics);
        let translation = match self.last_translation {
            Some((last, translation)) if last == key => translation,
            _ => self.translation(unit, key),
        };
        self.last_translation = Some((key, translation));
        if log::log_enabled!(target: "zakuro_gpu::diag", log::Level::Info) {
            use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
            static COUNTS: [AtomicU64; 3] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];
            let slot = match translation {
                Translation::Pending => 0,
                Translation::Failed => 1,
                Translation::Done(_) => 2,
            };
            COUNTS[slot].fetch_add(1, Relaxed);
            if (COUNTS[0].load(Relaxed) + COUNTS[1].load(Relaxed) + COUNTS[2].load(Relaxed)) % 3000 == 0 {
                let (pending, failed, done) = (COUNTS[0].swap(0, Relaxed), COUNTS[1].swap(0, Relaxed), COUNTS[2].swap(0, Relaxed));
                let kinds = self.translated.values().fold([0; 3], |mut n, t| {
                    n[match t { Translation::Pending => 0, Translation::Failed => 1, Translation::Done(_) => 2 }] += 1;
                    n
                });
                log::info!(target: "zakuro_gpu::diag", "3000 GPU-shaded draws: {pending} pending, {failed} interpreted for good, {done} translated; programs now {} pending, {} failed, {} done", kinds[0], kinds[1], kinds[2]);
            }
        }
        match translation {
            Translation::Pending => {
                crate::stats::fell_back(crate::stats::FALL_TRANSLATING);
                (VertexStage::Interpreted, true)
            }
            Translation::Failed => (VertexStage::Interpreted, false),
            Translation::Done(module) => (VertexStage::Translated(module), false),
        }
    }

    /// whether a draw with this geometry shader can go to the GPU: its
    /// translation is made (started the first time it is asked about).
    pub(super) fn geometry_ready(&mut self, unit: &ShaderUnit, geometry: &GeometryShading, semantics: [u32; 24]) -> bool {
        self.shades && self.translates && matches!(self.geometry_translation(unit, geometry, semantics), Translation::Done(_))
    }

    /// how far the translation of a vertex program and the geometry
    /// program after it got, by a key from both programs' reachable code
    /// and the layout between them, the compiler starting on it the first
    /// time.
    fn geometry_translation(&mut self, unit: &ShaderUnit, geometry: &GeometryShading, semantics: [u32; 24]) -> Translation {
        let mix = |hash: u64, word: u64| (hash ^ word).wrapping_mul(0x0100_0000_01B3).rotate_left(17);
        let layout = &geometry.layout;
        let fixed_word = layout.fixed.map_or(0, |(fixed, start)| ((fixed as u64) << 32) | start as u64);
        let layout_hash = [
            layout.per_vertex as u64,
            layout.per_invocation as u64,
            layout.vertex_mask as u64,
            layout.input_map,
            fixed_word,
            layout.slots as u64,
        ]
        .into_iter()
        .fold(0x6765_6F6D_6574_7279, mix);
        let raw = (mix(mix(mix(unit.fingerprint(), geometry.unit.fingerprint()), geometry.unit.entry_point as u64), layout_hash), unit.entry_point, semantics);
        if let Some((last, translation)) = self.last_geometry {
            if last == raw {
                return translation;
            }
        }
        let key = match self.reached.get(&raw) {
            Some(&reached) => reached,
            None => {
                let reach = |unit: &ShaderUnit| unit.prepared().and_then(|program| glsl::reach_hash(&program, unit.entry_point));
                let reached = match (reach(unit), reach(geometry.unit)) {
                    (Some(vertex), Some(geometry_hash)) => {
                        (mix(mix(mix(vertex, geometry_hash), geometry.unit.entry_point as u64), layout_hash), unit.entry_point, semantics)
                    }
                    _ => raw,
                };
                self.reached.insert(raw, reached);
                reached
            }
        };
        let translation = match self.translated.get(&key) {
            Some(&translation) => translation,
            None => {
                match (unit.prepared(), geometry.unit.prepared()) {
                    (Some(vertex), Some(program)) => {
                        self.translated.insert(key, Translation::Pending);
                        let keep = self.kept_pipelines.as_deref().map(|cache| Arc::from(programs_dir(cache)));
                        self.hand(Job::TranslateGeometry(key, vertex, program, geometry.unit.entry_point, *layout, keep));
                    }
                    _ => {
                        self.translated.insert(key, Translation::Failed);
                    }
                }
                self.translated[&key]
            }
        };
        self.last_geometry = Some((raw, translation));
        translation
    }

    /// how far a program's translation got, the compiler starting on it the
    /// first time the program is seen.
    fn translation(&mut self, unit: &ShaderUnit, key: ProgramKey) -> Translation {
        // translations go by the code the program can reach, which programs
        // left in memory around it don't change
        let key = match self.reached.get(&key) {
            Some(&reached) => reached,
            None => {
                let reached = unit
                    .prepared()
                    .and_then(|program| glsl::reach_hash(&program, key.1))
                    .map_or(key, |hash| (hash, key.1, key.2));
                self.reached.insert(key, reached);
                reached
            }
        };
        if let Some(&translation) = self.translated.get(&key) {
            return translation;
        }
        match unit.prepared() {
            Some(program) => {
                self.translated.insert(key, Translation::Pending);
                let keep = self.kept_pipelines.as_deref().map(|cache| Arc::from(programs_dir(cache)));
                self.hand(Job::Translate(key, program, keep));
            }
            None => {
                self.translated.insert(key, Translation::Failed);
                log::debug!(
                    target: "zakuro_gpu::programs",
                    "program {:016X} from {} stays interpreted, it was not prepared",
                    key.0,
                    key.1
                );
            }
        }
        self.translated[&key]
    }

    /// has the compiler do a job, or does it here, when waiting for it or
    /// when there is no compiler.
    fn hand(&mut self, job: Job) {
        let job = match self.waits {
            true => job,
            false => match self.compiler.send(job) {
                Some(job) => job,
                None => return,
            },
        };
        let (made, compiled_new) = work(job, &self.device, self.pipeline_cache, self.layout, self.fragment_modules(), self.tess_shaders, self.dynamic, self.depth_format, self.libraries.as_deref());
        if compiled_new {
            self.pipeline_cache_dirty = true;
        }
        self.take(made);
    }

    /// takes in what the compiler made since last time.
    fn collect(&mut self) {
        while self.compiler.outstanding > 0 {
            let Ok(made) = self.compiler.made.try_recv() else {
                break;
            };
            self.compiler.outstanding -= 1;
            self.take(made);
        }
    }

    fn take(&mut self, made: Made) {
        // a translation may have come in or gone back to the interpreter
        self.last_translation = None;
        self.last_geometry = None;
        match made {
            Made::Translated(key, Ok((words, source))) => {
                let module = match self.modules.get(&source) {
                    Some(&module) => module,
                    None => {
                        let info = vk::ShaderModuleCreateInfo::default().code(&words);
                        // SAFETY: the words are SPIR-V naga made and validated
                        match unsafe { self.device.create_shader_module(&info, None) } {
                            Ok(module) => {
                                self.modules.insert(source, module);
                                module
                            }
                            Err(error) => {
                                log::warn!("could not create a translated program's module, {error}, interpreting it");
                                self.translated.insert(key, Translation::Failed);
                                return;
                            }
                        }
                    }
                };
                self.program_of.entry(module).or_insert(key);
                self.translated.insert(key, Translation::Done(module));
            }
            // the compiler said why
            Made::Translated(key, Err(_)) => {
                self.translated.insert(key, Translation::Failed);
            }
            Made::Compiled(key, Ok(pipeline)) => {
                match self.pipelines.entry(key) {
                    Entry::Vacant(entry) => {
                        if let Some((since, _)) = self.stand_ins.remove(&key) {
                            log::info!(target: "zakuro_gpu::pipelines", "generic stand-in ends: its pipeline came after {:.0} ms", since.elapsed().as_secs_f64() * 1000.0);
                        }
                        entry.insert(pipeline);
                        self.remember(key);
                    }
                    // a draw made it meanwhile
                    // SAFETY: nothing recorded uses the one just made
                    Entry::Occupied(_) => unsafe { self.device.destroy_pipeline(pipeline, None) },
                }
            }
            Made::Compiled(key, Err(error)) => {
                if key.tess {
                    log::warn!("tessellated pipeline could not be compiled ({error}), drawing flat");
                } else {
                    match key.vertex {
                        // a translated program the driver turns down goes back to
                        // the interpreter
                        VertexStage::Translated(failed) => {
                            log::warn!("a translated vertex shader could not be used, {error}, interpreting it");
                            for translation in self.translated.values_mut() {
                                if *translation == Translation::Done(failed) {
                                    *translation = Translation::Failed;
                                }
                            }
                        }
                        // the generic fragment shader goes on drawing it
                        _ => log::warn!("could not compile a pipeline, {error}, drawing through the generic one"),
                    }
                }
            }
        }
    }

    /// copies what the vertex shader reads into the batch, and says where
    /// the program, the rest of what it reads, the inputs and the indices
    /// went.
    fn stage_shading<M: GpuMemory>(
        &mut self,
        memory: &mut M,
        shading: &Shading,
        depth_map: DepthMap,
        stage_program: bool,
        tex0_info: (&str, u64),
    ) -> Result<([(u64, u64); 4], usize), String> {
        let unit = shading.unit;
        let program = if stage_program {
            let fingerprint = unit.fingerprint();
            let offset = match self.programs.get(&fingerprint) {
                Some(&offset) => offset,
                None => {
                    let offset = self.stage(PROGRAM_BYTES, self.storage_alignment)?;
                    // the program, then its descriptors, each a run as fast as
                    // copying, a chain of the two goes a word at a time
                    let (program, descriptors) = self.ring(offset, PROGRAM_BYTES).as_chunks_mut::<4>().0.split_at_mut(unit.program.len());
                    for (out, word) in program.iter_mut().zip(unit.program.iter()) {
                        *out = word.to_le_bytes();
                    }
                    for (out, word) in descriptors.iter_mut().zip(unit.descriptors.iter()) {
                        *out = word.to_le_bytes();
                    }
                    self.programs.insert(fingerprint, offset);
                    offset
                }
            };
            (offset, PROGRAM_BYTES)
        } else {
            (0, 0)
        };

        // only the input registers the program reads are worked out, the
        // others read zero. for each, the byte its attribute starts at in
        // the first vertex, the bytes from one vertex to the next, and
        // offset | type << 8 | count << 16, no count reading the default
        let read = unit.inputs_read();
        let mut reads = [0usize; INPUT_REGISTERS];
        let mut count = 0;
        for register in (0..INPUT_REGISTERS).filter(|r| read & (1 << r) != 0) {
            reads[count] = register;
            count += 1;
        }
        let registers = &reads[..count];
        let mut attributes = [[0u32; 4]; INPUT_REGISTERS];
        let mut defaults = [crate::shader::ZERO; INPUT_REGISTERS];
        let mut starts = [0u32; 12];

        // Non-destructive 3D mesh replacement & live export (`mesh_mod`):
        let mut mesh_replacement: Option<Arc<crate::mesh_mod::ReplacementMesh>> = None;
        if shading.geometry.is_none() && shading.indices.len() >= 18 && shading.indices.len() % 3 == 0 {
            if let Some(reg) = crate::mesh_mod_registry() {
                if reg.replacement_count() > 0 || reg.is_dumping() {
                    let max_vert_plus_one = shading.indices.iter().copied().max().unwrap_or(0) as usize + 1;
                    if max_vert_plus_one >= 3 && max_vert_plus_one <= 32768 {
                        let mesh_hash_opt = match shading.inputs {
                            Inputs::Decoded(decoded) if decoded.len() >= max_vert_plus_one => Some(
                                crate::mesh_mod::compute_mesh_hash(
                                    read as u32,
                                    shading.indices,
                                    |i| [decoded[i][0][0], decoded[i][0][1], decoded[i][0][2]],
                                    max_vert_plus_one,
                                ),
                            ),
                            Inputs::Raw(raw) => raw.fields[0].and_then(|pf| {
                                let (addr, len) = *raw.arrays.get(pf.array)?;
                                let bytes = memory.slice(addr, len as usize)?;
                                let def0 = raw.defaults[0];
                                Some(crate::mesh_mod::compute_mesh_hash(
                                    read as u32,
                                    shading.indices,
                                    |i| {
                                        let v = crate::mesh_mod::decode_raw_attr(
                                            bytes, i, pf.stride, pf.offset, pf.ty, pf.count, def0,
                                        );
                                        [v[0], v[1], v[2]]
                                    },
                                    max_vert_plus_one,
                                ))
                            }),
                            _ => None,
                        };
                        if let Some(mesh_hash) = mesh_hash_opt {
                            if reg.is_dumping() && self.pass != Pass::Twin {
                                let mut field_counts = [0u32; INPUT_REGISTERS];
                                let decoded_vec: Option<Vec<[Vec4; INPUT_REGISTERS]>> = match shading.inputs {
                                    Inputs::Decoded(decoded) if decoded.len() >= max_vert_plus_one => {
                                        for &r in registers {
                                            field_counts[r] = 4;
                                        }
                                        Some(decoded[..max_vert_plus_one].to_vec())
                                    }
                                    Inputs::Raw(raw) => {
                                        for &r in registers {
                                            if let Some(f) = raw.fields[r] {
                                                field_counts[r] = f.count;
                                            }
                                        }
                                        let mut out = vec![raw.defaults; max_vert_plus_one];
                                        let mut ok = true;
                                        for (arr_idx, &(addr, len)) in raw.arrays.iter().enumerate() {
                                            if !registers.iter().any(|&r| raw.fields[r].is_some_and(|f| f.array == arr_idx)) {
                                                continue;
                                            }
                                            let Some(bytes) = memory.slice(addr, len as usize) else {
                                                ok = false;
                                                break;
                                            };
                                            for &r in registers {
                                                if let Some(f) = raw.fields[r].filter(|f| f.array == arr_idx) {
                                                    for (vi, vregs) in out.iter_mut().enumerate() {
                                                        vregs[r] = crate::mesh_mod::decode_raw_attr(
                                                            bytes, vi, f.stride, f.offset, f.ty, f.count, raw.defaults[r],
                                                        );
                                                    }
                                                }
                                            }
                                        }
                                        ok.then_some(out)
                                    }
                                    _ => None,
                                };
                                if let Some(ref dv) = decoded_vec {
                                    reg.maybe_dump(
                                        mesh_hash,
                                        read as u32,
                                        registers,
                                        dv,
                                        shading.indices,
                                        &field_counts,
                                        tex0_info.0,
                                        tex0_info.1,
                                    );
                                }
                            }
                            if let Some(rep) = reg.get(mesh_hash) {
                                mesh_replacement = Some(rep.clone());
                            }
                        }
                    }
                }
            }
        }

        let input_bytes = if let Some(ref rep) = mesh_replacement {
            let stride = registers.len() as u32 * 16;
            for (slot, &register) in registers.iter().enumerate() {
                defaults[register] = rep.meta.reg_defaults[register];
                attributes[register] = [0, stride, (slot as u32 * 16) | (3 << 8) | (4 << 16), 0];
            }
            ((rep.vertices.len() * registers.len()).max(1) * 16) as u64
        } else {
            match shading.inputs {
                Inputs::Decoded(decoded) => {
                    // the registers a vertex reads in turn, four floats each
                    let stride = registers.len() as u32 * 16;
                    for (slot, &register) in registers.iter().enumerate() {
                        attributes[register] = [0, stride, (slot as u32 * 16) | 3 << 8 | 4 << 16, 0];
                    }
                    ((decoded.len() * registers.len()).max(1) * 16) as u64
                }
                Inputs::Raw(raw) => {
                    // each array from a word on, and a word after the last, a
                    // value can run into the word after its own
                    let mut total = 0;
                    for (start, &(_, len)) in starts.iter_mut().zip(&raw.arrays) {
                        *start = total;
                        total += len.div_ceil(4) * 4;
                    }
                    for &register in registers {
                        defaults[register] = raw.defaults[register];
                        if let Some(field) = raw.fields[register] {
                            let format = field.offset | field.ty << 8 | field.count << 16;
                            attributes[register] = [starts[field.array], field.stride, format, 0];
                        }
                    }
                    total as u64 + 4
                }
            }
        };
        // the arrays go in as slices, a flattened iterator has no length to
        // reserve by and pushes a word at a time
        let mut block = std::mem::take(&mut self.shading);
        let words = &mut block.words;
        words.clear();
        words.extend(unit.float_uniforms.as_flattened().iter().map(|value| value.to_bits()));
        for [count, start, step, _] in unit.int_uniforms {
            words.extend([count as u32, start as u32, step as i8 as u32, 0]);
        }
        words.extend([unit.bool_uniforms as u32, unit.entry_point, 0, 0]);
        words.extend(shading.semantics);
        words.extend([depth_map.scale.to_bits(), depth_map.offset.to_bits(), 0, 0]);
        let (x, y, width, height) = shading.viewport;
        words.extend([x, y, width, height].map(f32::to_bits));
        words.extend_from_slice(attributes.as_flattened());
        words.extend(defaults.as_flattened().iter().map(|value| value.to_bits()));
        let shading_size = match &shading.geometry {
            Some(geometry) => {
                let unit = geometry.unit;
                words.extend(unit.float_uniforms.as_flattened().iter().map(|value| value.to_bits()));
                for [count, start, step, _] in unit.int_uniforms {
                    words.extend([count as u32, start as u32, step as i8 as u32, 0]);
                }
                words.extend([unit.bool_uniforms as u32, unit.entry_point, 0, 0]);
                GEOMETRY_SHADING_SIZE
            }
            None => SHADING_SIZE,
        };
        let uniforms = self.stage_block(&mut block, shading_size, self.storage_alignment.max(self.uniform_alignment));
        self.shading = block;
        let uniforms = uniforms?;

        // the draw in between reads the vertices its own draw staged just
        // before, only its uniforms differ
        let active_indices: &[u32] = match &mesh_replacement {
            Some(rep) => &rep.indices,
            None => shading.indices,
        };
        let index_bytes = (active_indices.len() * 4) as u64;
        if let Some((batch, inputs, indices)) = self.twinned_inputs.filter(|_| self.pass == Pass::Twin) {
            if batch == self.batch && inputs.1 == input_bytes && indices.1 == index_bytes {
                return Ok(([program, (uniforms, shading_size), inputs, indices], active_indices.len()));
            }
        }

        let inputs = self.stage(input_bytes, self.storage_alignment)?;
        if let Some(ref rep) = mesh_replacement {
            let staging = self.ring(inputs, input_bytes);
            rep.pack_for_registers(registers, staging);
        } else {
            match shading.inputs {
                Inputs::Decoded(decoded) => {
                    let staging = self.ring(inputs, input_bytes);
                    // the inner loop copies a register at a time, simple enough to
                    // run at memory speed, a vertex can have thousands of them
                    let mut out = staging.as_chunks_mut::<16>().0.iter_mut();
                    for input in decoded {
                        for &register in registers {
                            let Some(slot) = out.next() else { break };
                            let [x, y, z, w] = input[register].map(f32::to_le_bytes);
                            *slot = [x[0], x[1], x[2], x[3], y[0], y[1], y[2], y[3], z[0], z[1], z[2], z[3], w[0], w[1], w[2], w[3]];
                        }
                    }
                }
                Inputs::Raw(raw) => {
                    for (&(addr, len), &start) in raw.arrays.iter().zip(&starts) {
                        let bytes = memory.slice(addr, len as usize).ok_or("a vertex array is not in one piece")?;
                        self.ring(inputs + start as u64, len as u64).copy_from_slice(bytes);
                    }
                }
            }
        }

        let indices = self.stage(index_bytes, 4)?;
        #[cfg(target_endian = "little")]
        {
            // SAFETY: the ring range was staged for these u32 indices
            unsafe {
                std::ptr::copy_nonoverlapping(
                    active_indices.as_ptr() as *const u8,
                    self.ring(indices, index_bytes).as_mut_ptr(),
                    index_bytes as usize,
                );
            }
        }
        #[cfg(not(target_endian = "little"))]
        for (out, index) in self.ring(indices, index_bytes).as_chunks_mut::<4>().0.iter_mut().zip(active_indices) {
            *out = index.to_le_bytes();
        }
        if self.pass == Pass::Twinned {
            self.twinned_inputs = Some((self.batch, (inputs, input_bytes), (indices, index_bytes)));
        }
        Ok(([program, (uniforms, shading_size), (inputs, input_bytes), (indices, index_bytes)], active_indices.len()))
    }

    pub(crate) fn take_replay_placed_delta(&mut self) -> Option<crate::interpolation::UniformDelta> {
        let pending = self.replay_placed_pending?;
        match self.replay_slots[pending.slot_idx].ops.get(pending.op_idx) {
            Some(ReplayOp::Draw { delta: Some(delta), .. }) => Some(delta.clone()),
            _ => {
                self.replay_placed_pending = None;
                None
            }
        }
    }

    fn collect_unclipped_triangles(u: PlacedUnclipped<'_>, out: &mut Vec<u32>) {
        out.clear();
        let count = u.order.map_or(u.shaded.len(), <[usize]>::len);
        let at = |i: usize| u.order.map_or(i, |order| order[i]) as u32;
        for (ia, ib, ic) in super::assemble(u.topology, count) {
            out.extend([at(ia), at(ib), at(ic)]);
        }
    }

    fn capture_replay_placed_before(
        &mut self,
        vertices: &[Screen],
        unclipped: Option<PlacedUnclipped<'_>>,
        size: (f32, f32),
        depth_map: DepthMap,
    ) {
        let Some(pending) = self.replay_placed_pending.take() else {
            return;
        };
        let Some(ReplayOp::Draw { placed_lerp, .. }) =
            self.replay_slots[pending.slot_idx].ops.get_mut(pending.op_idx)
        else {
            return;
        };
        match placed_lerp {
            Some(PlacedLerp::Clipped { before, now, .. }) => {
                if let Some(u) = unclipped {
                    if u.shaded.len() == now.len() {
                        *before = u.shaded.to_vec();
                    }
                }
            }
            Some(PlacedLerp::Direct { before, now, .. }) => {
                if unclipped.is_none_or(|u| u.all_inside) {
                    let mut packed = Vec::with_capacity(vertices.len());
                    Self::pack_placed_vertices(vertices, size, depth_map, pending.flip, &mut packed);
                    if packed.len() == now.len() {
                        *before = packed;
                    }
                } else if let Some(u) = unclipped {
                    // `now` had all vertices in front of `w >= 1e-5`, but `before`
                    // had at least one vertex behind the camera: upgrade to `Clipped`
                    // so replay interpolates in clip space before clipping.
                    if !self.replay_placed_now_shaded.is_empty()
                        && u.shaded.len() == self.replay_placed_now_shaded.len()
                    {
                        *placed_lerp = Some(PlacedLerp::Clipped {
                            before: u.shaded.to_vec(),
                            now: std::mem::take(&mut self.replay_placed_now_shaded),
                            triangles: std::mem::take(&mut self.replay_placed_now_tris),
                            viewport: pending.viewport,
                            size: pending.size,
                            cull_mode: pending.cull_mode,
                            depth_map: pending.depth_map,
                            flip: pending.flip,
                        });
                    }
                }
            }
            None => {}
        }
    }

    pub(super) fn draw<M: GpuMemory>(&mut self, memory: &mut M, draw: &Draw) -> Result<(), String> {
        let pass = self.pass;
        if pass == Pass::ReplayPlacedBefore {
            if let Geometry::Placed { vertices, unclipped, .. } = draw.geometry {
                self.capture_replay_placed_before(
                    vertices,
                    unclipped,
                    (draw.width as f32, draw.height as f32),
                    draw.depth_map,
                );
            }
            return Ok(());
        }
        let delta = self.pending_delta.take();
        self.replay_placed_pending = None;
        if pass == Pass::Twin && !self.twins {
            return Ok(());
        }
        if pass != Pass::Twin {
            self.twinned_inputs = None;
        }
        let [left, bottom, right, top] = draw.scissor;
        let (left, bottom) = (left.max(0), bottom.max(0));
        let (right, top) = (right.min(draw.width as i32), top.min(draw.height as i32));
        let empty = match draw.geometry {
            Geometry::Placed { indices, .. } => indices.is_empty(),
            Geometry::Shaded(shading) => shading.indices.is_empty(),
        };
        if empty || right <= left || top <= bottom {
            return Ok(());
        }
        // blocks used again add nothing to the ring, so a batch can run on
        // past where it used to be handed over, which moves when that
        // happens but not what is drawn
        if self.used > self.ring_flush() {
            if self.ring_target_size < RING_MAX {
                self.ring_target_size = (self.ring_target_size * 2).min(RING_MAX);
            }
            self.submit()?;
        }
        self.begin()?;

        // the rows of memory the draw can touch, window rows run up from the
        // bottom of the buffer
        let rows = ((draw.height as i32 - top) as u32, (draw.height as i32 - bottom) as u32);
        // titles draw both screens into one buffer, the bottom one into the
        // start of the top one's memory. a taller buffer over the same memory
        // takes the draw, its first rows of memory are the window's top rows,
        // so the window goes up by the rows it lacks
        let target_key = TargetKey {
            color_addr: draw.target,
            color_format: draw.format,
            width: draw.width,
            height: draw.height,
            depth: draw.depth,
        };
        let (height, color, depth) = match self.last_target {
            Some((cached, height, color, depth))
                if cached == target_key
                    && self.surfaces[color].checked
                    && depth.is_none_or(|d| self.surfaces[d].checked) =>
            {
                (height, color, depth)
            }
            _ => {
                let height = self.taller(draw.target, Kind::Color(draw.format), draw.width, draw.height);
                let height = match draw.depth {
                    Some((addr, bytes)) if self.taller(addr, Kind::Depth(bytes), draw.width, draw.height) != height => draw.height,
                    _ => height,
                };
                // a flush looking one of them up drops what the other had checked
                let (color, depth) = loop {
                    let size = (draw.width, height);
                    let color = self.surface_rows(memory, draw.target, size, Kind::Color(draw.format), true, Some(rows))?;
                    let depth = match draw.depth {
                        Some((addr, bytes)) => Some(self.surface_rows(memory, addr, size, Kind::Depth(bytes), true, Some(rows))?),
                        None => None,
                    };
                    if self.surfaces[color].checked && depth.is_none_or(|d| self.surfaces[d].checked) {
                        break (color, depth);
                    }
                };
                self.last_target = Some((target_key, height, color, depth));
                (height, color, depth)
            }
        };
        let raise = (height - draw.height) as i32;
        let (bottom, top) = (bottom + raise, top + raise);

        // frame interpolation draws it into the twins of its buffers too, the
        // draw in between where it moved, as it is where its buffers or what
        // it reads have twins, which hold the picture in between
        let bloom_surface = !twin_bloom()
            && matches!(self.surfaces[color].kind, Kind::Color(_))
            && self.surfaces[color].width <= 128
            && self.surfaces[color].height <= 256;
        let replay_twin = if self.replay_mode && self.twins && !self.replay_slots[self.replay_build].overflowed {
            let slot = &self.replay_slots[self.replay_build];
            let reads_replay_twin = draw.textures.iter().flatten().filter_map(|bound| bound.drawn).any(|drawn| {
                self.texture_source(&drawn).is_some_and(|(src, _)| slot.is_twinned(src))
            });
            let want = delta.is_some()
                || slot.is_twinned(color)
                || depth.is_some_and(|d| slot.is_twinned(d))
                || reads_replay_twin;
            if want {
                let made = self.replay_ensure_twin(color).and_then(|()| depth.map_or(Ok(()), |d| self.replay_ensure_twin(d)));
                if let Err(error) = made {
                    log::error!("the GPU could not prepare replay twin, {error}");
                    self.replay_slots[self.replay_build].overflowed = true;
                    false
                } else {
                    true
                }
            } else {
                false
            }
        } else {
            false
        };
        let twinned = !self.replay_mode
            && self.twins
            && match pass {
                Pass::Real => {
                    self.surfaces[color].twinned
                        || (!bloom_surface
                            && (depth.is_some_and(|depth| self.surfaces[depth].twinned)
                                || draw.textures.iter().flatten().filter_map(|bound| bound.drawn).any(|drawn| self.reads_twin(&drawn))))
                }
                Pass::Twinned | Pass::Twin | Pass::ReplayPlacedBefore => true,
            };
        if twinned {
            // what the buffers hold before the draw, the title's own goes
            // into them first
            let made = self.make_twin(color).and_then(|()| depth.map_or(Ok(()), |depth| self.make_twin(depth)));
            if let Err(error) = made {
                log::error!("the GPU could not draw the pictures in between, {error}");
                self.set_twins(false);
                if pass == Pass::Twin {
                    return Ok(());
                }
            }
        }
        let twinned = twinned && self.twins;
        // drawn here as the title made it, and into the twins here or in the
        // draw in between that follows
        let real = pass != Pass::Twin;
        let twin = twinned && pass != Pass::Twinned;

        let flip = 0u8;
        // the units sampling a surface's own image rather than a copy, whose
        // rows the fragment shader reads the other way up
        let mut direct = 0u8;
        let mut views = [self.blank.view; 3];
        let mut twin_views = [self.blank.view; 3];
        let mut samplers = [vk::Sampler::null(); 3];
        let mut twin_samplers = [vk::Sampler::null(); 3];
        let mut enabled = 0;
        for (unit, bound) in draw.textures.iter().enumerate() {
            match bound {
                Some(bound) => {
                    let smallest = match bound.drawn {
                        Some(drawn) => match self.direct_source(&drawn, color) {
                            Some(source) => {
                                views[unit] = self.surface_view(source, false);
                                twin_views[unit] = if replay_twin {
                                    if self.replay_slots[self.replay_build].is_twinned(source) {
                                        self.surfaces[source].twin.as_ref().map_or(views[unit], |img| img.view)
                                    } else {
                                        views[unit]
                                    }
                                } else {
                                    self.surface_view(source, true)
                                };
                                direct |= 1 << unit;
                                0
                            }
                            None => {
                                if real {
                                    views[unit] = self.copy_texture(&drawn, bound, false)?;
                                }
                                if twin {
                                    twin_views[unit] = self.copy_texture(&drawn, bound, true)?;
                                } else if replay_twin {
                                    twin_views[unit] = self.replay_record_copy_texture(&drawn, bound, views[unit])?;
                                }
                                0
                            }
                        },
                        None => {
                            let (view, smallest) = self.texture(bound)?;
                            (views[unit], twin_views[unit]) = (view, view);
                            smallest
                        }
                    };
                    // ZAKURO_SELF_LINEAR=1: a draw reading the target it draws
                    // into (the sky's ripple) is filtered linearly
                    let mut filters = bound.linear as u8 | (bound.min_linear as u8) << 1 | (bound.mip_linear as u8) << 2;
                    static SELF_LINEAR: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                    if *SELF_LINEAR.get_or_init(|| std::env::var_os("ZAKURO_SELF_LINEAR").is_some())
                        && bound.drawn.is_some_and(|d| d.addr & 0x00FF_FFFF == (draw.registers[0x11D] << 3) & 0x00FF_FFFF)
                    {
                        filters = 3;
                    }
                    let lod_bias_for = |target_scale: u32| -> i16 {
                        if smallest == 0 {
                            0
                        } else if bound.replacement.is_some() {
                            -128
                        } else {
                            let scale_bias = ((target_scale as f32).log2() * 256.0).round() as i32;
                            (bound.lod_bias as i32 + scale_bias).clamp(i16::MIN as i32, i16::MAX as i32) as i16
                        }
                    };
                    let real_scale = self.surfaces[color].scale;
                    let twin_scale = self.surfaces[color].twin_scale;
                    samplers[unit] = self.sampler(filters, bound.wrap_s, bound.wrap_t, smallest, lod_bias_for(real_scale))?;
                    twin_samplers[unit] = if (twin || replay_twin) && twin_scale != real_scale {
                        self.sampler(filters, bound.wrap_s, bound.wrap_t, smallest, lod_bias_for(twin_scale))?
                    } else {
                        samplers[unit]
                    };
                    enabled |= 1 << unit;
                }
                None => {
                    samplers[unit] = self.default_sampler;
                    twin_samplers[unit] = self.default_sampler;
                }
            }
        }
        static DRAW_LOG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *DRAW_LOG.get_or_init(|| std::env::var_os("ZAKURO_DRAW_LOG").is_some()) {
            // an inventory of the kinds of draw, each logged the first time
            // it is seen: what the target, the textures, the combiner and
            // the blend registers are
            static SEEN: std::sync::Mutex<Option<std::collections::HashSet<u64>>> = std::sync::Mutex::new(None);
            let mut hash = 0xcbf2_9ce4_8422_2325u64;
            let mut mix = |v: u64| hash = (hash ^ v).wrapping_mul(0x100_0000_01b3);
            // the combiner's constants change every frame in a fade, so
            // they stay out of the kind
            for r in 0x0C0..0x104 {
                if r % 8 != 3 {
                    mix(draw.registers[r] as u64);
                }
            }
            for texture in draw.textures {
                match texture {
                    Some(t) => {
                        mix(t.width as u64);
                        mix(t.height as u64);
                        mix(t.linear as u64 | (t.min_linear as u64) << 1);
                    }
                    None => mix(0),
                }
            }
            mix(draw.lighting.is_some() as u64 | (draw.fog as u64) << 1 | (draw.proctex as u64) << 2);
            mix((draw.width as u64) << 16 | draw.height as u64);
            mix(draw.registers[0x085] as u64);
            mix(draw.registers[0x11C] as u64);
            mix(draw.registers[0x11D] as u64);
            mix(draw.registers[0x104] as u64);
            mix(draw.registers[0x107] as u64);
            let mut seen = SEEN.lock().unwrap();
            let seen = seen.get_or_insert_with(Default::default);
            if seen.len() < 600 && seen.insert(hash) {
                let tex: Vec<String> = draw
                    .textures
                    .iter()
                    .map(|t| t.as_ref().map_or("-".to_owned(), |t| format!("{}x{}{}{}", t.width, t.height, if t.linear { "L" } else { "n" }, if t.min_linear { "l" } else { "n" })))
                    .collect();
                log::info!(
                    target: "zakuro_gpu::diag",
                    "draw kind {hash:016x}: target {}x{} tex [{}] light {} fog {} proc {} blend {:08x} {:08x} func {:08x} tev0 {:08x} {:08x} {:08x} {:08x} env {:08x} tex0 at {:08x} fmt {:x} depth buf {:08x} color buf {:08x} alpha {:08x} depthreg {:08x}",
                    draw.width, draw.height, tex.join(" "), draw.lighting.is_some(), draw.fog, draw.proctex,
                    draw.registers[0x100], draw.registers[0x101], draw.registers[0x102],
                    draw.registers[0x0C0], draw.registers[0x0C1], draw.registers[0x0C2], draw.registers[0x0C3], draw.registers[0x0C4],
                    draw.registers[0x085] << 3, draw.registers[0x08E] & 0xF, draw.registers[0x11C] << 3, draw.registers[0x11D] << 3, draw.registers[0x104], draw.registers[0x107],
                );
            }
        }
        // test switch: ZAKURO_SKIP_TEX=<hex prefix>,... drops the draws whose
        // texture 0 address starts with one of them, to find which draw makes
        // what on screen
        static SKIP_TEX: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
        let skip = SKIP_TEX.get_or_init(|| {
            std::env::var("ZAKURO_SKIP_TEX").map(|v| v.split(',').map(|p| p.trim().to_lowercase()).filter(|p| !p.is_empty()).collect()).unwrap_or_default()
        });
        if !skip.is_empty() && draw.textures[0].is_some() {
            let address = format!("{:08x}", draw.registers[0x085] << 3);
            if skip.iter().any(|prefix| address.starts_with(prefix.as_str())) {
                return Ok(());
            }
        }
        let tables = match draw.lighting.is_some() || draw.proctex || draw.fog {
            true => self.tables(draw.tables, draw.proctex_tables, draw.fog_table)?,
            false => 0,
        };

        let (width, height) = (draw.width as f32, draw.height as f32);
        let depth_map = draw.depth_map;
        self.collect();
        let (vertex, translating) = match draw.geometry {
            Geometry::Placed { .. } => (VertexStage::Placed, false),
            Geometry::Shaded(shading) => {
                let stage = self.vertex_stage(shading);
                // a geometry draw has nothing to stand in for its shader
                if shading.geometry.is_some() && !matches!(stage.0, VertexStage::Translated(_)) {
                    return Err(GEOMETRY_NOT_READY.to_owned());
                }
                stage
            }
        };
        let is_shaded = matches!(draw.geometry, Geometry::Shaded(_));

        let r = draw.registers;
        let texture_config = (r[REG_TEXTURE_CONFIG] & !7) | enabled;
        // what the draw may change
        let color_mask = if r[REG_COLOR_BUFFER_WRITE] != 0 { (r[REG_DEPTH_COLOR_MASK] >> 8) & 0xF } else { 0 };
        let mask = r[REG_DEPTH_COLOR_MASK];
        let writable = r[REG_DEPTH_STENCIL_WRITE] != 0;
        let depth_test = mask & 1 != 0;
        let depth_write = writable && mask & (1 << 12) != 0;
        let stencil_test = draw.depth.is_some_and(|(_, bytes)| bytes == 4) && r[REG_STENCIL_TEST] & 1 != 0;
        // test switch: ZAKURO_DEPTH_TEST_NOWRITE=0 draws what tests depth
        // without writing it (the translucent layers) over everything
        let depth_compare = if depth_test && (depth_write || nowrite_tests()) {
            COMPARES[((mask >> 4) & 7) as usize]
        } else {
            vk::CompareOp::ALWAYS
        };
        let uses_depth_values = depth.is_some() && (depth_write || (depth_test && depth_compare != vk::CompareOp::ALWAYS));

        let depth_flags = depth_map.w_buffer as u32 | (is_shaded as u32) << 1;
        // the depth map goes through the viewport where it fits, and what
        // the CPU placed carries its depth in its position, so the fragment
        // shader leaves depth alone and the GPU skips what is hidden before
        // shading it. when depth values are unused, or ZAKURO_HW_WBUFFER=1
        // tests monotonic z/w depth in hardware, gl_FragDepth stays off while
        // fog still computes linear w-depth in fragment_depth()
        let mapped = (depth_map.offset, depth_map.offset - depth_map.scale);
        let (writes_depth, depth_range) = match draw.geometry {
            _ if depth_map.w_buffer => (uses_depth_values && !hw_wbuffer(), (0.0, 1.0)),
            Geometry::Placed { .. } => (false, (0.0, 1.0)),
            Geometry::Shaded(_) if [mapped.0, mapped.1].iter().all(|d| (0.0..=1.0).contains(d)) => (false, mapped),
            // past 0..1: the viewport maps it all the same where the device
            // allows, and a depth attachment of fixed point clamps to 0..1
            // as the shader did
            Geometry::Shaded(_) if self.unrestricted_depth => (false, mapped),
            Geometry::Shaded(_) => (uses_depth_values, (0.0, 1.0)),
        };
        {
            static LOG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            if *LOG.get_or_init(|| std::env::var_os("ZAKURO_DEPTH_LOG").is_some()) {
                use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
                static N: [AtomicU64; 3] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];
                let past = matches!(draw.geometry, Geometry::Shaded(_)) && ![mapped.0, mapped.1].iter().all(|d| (0.0..=1.0).contains(d));
                let kind = if depth_map.w_buffer { 0 } else if past { 1 } else { 2 };
                let n = N[kind].fetch_add(1, Relaxed);
                if n % 2000 == 0 {
                    log::info!(target: "zakuro_gpu::diag", "depth map: w-buffer {} / past 0..1 {} / in range {} draws so far; this one {} scale {} offset {} placed {}",
                        N[0].load(Relaxed), N[1].load(Relaxed), N[2].load(Relaxed), ["w-buffer", "past 0..1", "in range"][kind], depth_map.scale, depth_map.offset, matches!(draw.geometry, Geometry::Placed { .. }));
                }
            }
        }
        // only the bits compile_pipeline reads, so draws that differ
        // elsewhere share a pipeline
        // blending that adds one of the fragment to none of the pixel is no
        // blending, and left on it still reads every pixel it writes: off.
        // ZAKURO_KEEP_COPY_BLEND=1 leaves it on, to measure
        static KEEP_COPY_BLEND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let keep_copy_blend = *KEEP_COPY_BLEND.get_or_init(|| std::env::var_os("ZAKURO_KEEP_COPY_BLEND").is_some());
        let blend = (r[REG_COLOR_OPERATION] & 0x100 != 0)
            .then_some(r[REG_BLEND_FUNC] & 0xFFFF_0707)
            .filter(|&config| keep_copy_blend || config != BLEND_COPY);
        let mut logic_op = LogicOp::read(r);
        let mut color_mask = color_mask;
        if !self.logic_ops {
            // without logic ops, a draw that keeps the colors can still just
            // not write them
            if logic_op == Some(LogicOp::Noop) {
                color_mask = 0;
            }
            logic_op = None;
        }
        // only the bits the shader reads, so draws that differ elsewhere
        // share a pipeline
        let mut fragment = [0u32; FRAGMENT_CONSTANTS];
        for (i, base) in STAGE_REGISTERS.into_iter().enumerate() {
            fragment[i] = r[base] & 0x0FFF_0FFF;
            fragment[6 + i] = r[base + 1] & 0x0077_7FFF;
            fragment[12 + i] = r[base + 2] & 0x000F_000F;
            fragment[18 + i] = r[base + 4] & 0x0003_0003;
        }
        fragment[24] = r[REG_UPDATE_BUFFER] & 0xFF00;
        fragment[25] = texture_config & 0x2707;
        // ZAKURO_NO_LIGHTING=1: no fragment lighting, a test of what it costs
        static NO_LIGHTING: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        fragment[26] = (draw.lighting.is_some() && !*NO_LIGHTING.get_or_init(|| std::env::var_os("ZAKURO_NO_LIGHTING").is_some())) as u32;
        // the lighting's shape as constants too, ZAKURO_DYNAMIC_LIGHTING=1
        // leaves it to the uniforms as before
        static DYNAMIC_LIGHTING: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if fragment[26] != 0 && !*DYNAMIC_LIGHTING.get_or_init(|| std::env::var_os("ZAKURO_DYNAMIC_LIGHTING").is_some()) {
            if let Some(lighting) = &draw.lighting {
                [fragment[30], fragment[31]] = lighting.shape();
            }
        }
        fragment[27] = r[REG_ALPHA_TEST] & 0x71;
        fragment[28] = depth_flags | ((writes_depth as u32) * WRITES_DEPTH);
        let pbr_cfg = crate::post_fx_config();
        let pbr_scene_mode = crate::post_fx_scene_mode();
        let is_top_3d_for_pbr = Self::is_top_3d_surface(&self.surfaces[color]);
        let has_proj_depth_for_pbr = depth_map.w_buffer || depth_map.scale.abs() > 0.01;
        let is_sky_like_for_pbr =
            !depth_write || !depth_test || depth_compare == vk::CompareOp::ALWAYS;
        let is_non_pbr_tex = draw.textures[0]
            .as_ref()
            .and_then(|t| t.replacement.as_ref())
            .and_then(|m| m.source_path())
            .is_some_and(|path| {
                path.components().any(|c| {
                    c.as_os_str()
                        .to_str()
                        .is_some_and(|s| {
                            s.eq_ignore_ascii_case("menu")
                                || s.eq_ignore_ascii_case("text")
                                || s.eq_ignore_ascii_case("info")
                                || s.eq_ignore_ascii_case("effect")
                                || s.eq_ignore_ascii_case("effects")
                        })
                })
            });
        let tess_proj_opt = match draw.geometry {
            Geometry::Shaded(shading) if shading.geometry.is_none() => {
                post_fx_vk::detect_proj_from_float_uniforms(&shading.unit.float_uniforms)
            }
            _ => None,
        };
        // KIU: Pit switches to alpha blending while flashing in flight. The
        // opaque and blended passes need the same silhouette. Match the shared
        // body material AND the observed submeshes; leave feathers/FX alone.
        let pit_surface = matches!(draw.geometry,
            Geometry::Shaded(s) if matches!(s.indices.len(), 1311 | 1359 | 138 | 750))
            && draw.textures[0].as_ref().and_then(|t| t.replacement.as_ref())
                .and_then(|m| m.source_path()).and_then(|p| p.file_name())
                .is_some_and(|n| n == "tex1_16x16_8C118C022F62B2C5_12_mip0.png");
        let tess_active = self.tess_shaders.is_some()
            && pbr_cfg.tess_active()
            && pbr_scene_mode != crate::PostFxSceneMode::Menu2d
            && is_top_3d_for_pbr
            && matches!(
                draw.geometry,
                Geometry::Shaded(s) if s.geometry.is_none() && s.indices.len() >= 18 && s.indices.len() % 3 == 0
            )
            && draw.lighting.is_some()
            && (blend.is_none() || pit_surface)
            && logic_op.is_none()
            && depth.is_some()
            && has_proj_depth_for_pbr
            && !is_sky_like_for_pbr
            && !is_non_pbr_tex
            && tess_proj_opt.is_some();

        if tess_active {
            static TESS_LOG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            if *TESS_LOG.get_or_init(|| std::env::var_os("ZAKURO_TESS_LOG").is_some()) {
                use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
                static N_TESS: AtomicU64 = AtomicU64::new(0);
                let n = N_TESS.fetch_add(1, Relaxed) + 1;
                if n <= 5 || n % 500 == 0 {
                    log::info!(
                        target: "zakuro_gpu::diag",
                        "Phong Tessellation active: {n} curved 3D draws so far (mode={:?}, indices={})",
                        pbr_cfg.tess_mode,
                        match draw.geometry { Geometry::Shaded(s) => s.indices.len(), _ => 0 }
                    );
                }
            }
        }

        // resolve the pipeline before staging geometry so translated draws skip
        // staging the 16.5 KiB program SSBO when not standing in with the
        // interpreter
        let dynamic = self.dynamic;
        let key = PipelineKey {
            blend: blend.filter(|_| !dynamic.blend),
            logic_op: logic_op.filter(|_| !dynamic.logic_op),
            mask: if dynamic.blend { 0xF } else { color_mask },
            depth: depth.is_some(),
            tess: tess_active,
            vertex,
            fragment,
        };
        let exact = matches!(draw.geometry, Geometry::Shaded(shading) if shading.geometry.is_some());
        let (pipeline, translated_vertex) = match exact {
            true => (self.exact_pipeline(key)?, matches!(key.vertex, VertexStage::Translated(_))),
            false => self.pipeline_for(key, translating)?,
        };

        // Diagnose exact pipeline hits separately from flat stand-ins, once per material.
        static TRACE_ROUND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *TRACE_ROUND.get_or_init(|| std::env::var_os("ZAKURO_TRACE_ROUND").is_some()) && is_top_3d_for_pbr {
            if let Geometry::Shaded(s) = draw.geometry {
                let path = draw.textures[0].as_ref().and_then(|t| t.replacement.as_ref())
                    .and_then(|m| m.source_path()).map(|p| p.display().to_string()).unwrap_or_default();
                let exact_hit = tess_active && self.pipelines.get(&key) == Some(&pipeline);
                let data = format!("n={} tess={} exact={} lit={} proj={} blend={} depth={} sky={} geom={} tex={}",
                    s.indices.len(), tess_active, exact_hit, draw.lighting.is_some(), tess_proj_opt.is_some(),
                    blend.is_some(), depth.is_some(), is_sky_like_for_pbr, s.geometry.is_some(), path);
                static SEEN_ROUND: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<String>>> =
                    std::sync::LazyLock::new(Default::default);
                if let Ok(mut seen) = SEEN_ROUND.lock() {
                    if seen.len() < 4000 && seen.insert(data.clone()) { log::info!(target:"zakuro_gpu::diag", "round {data}"); }
                }
            }
        }

        let (vertex_count, (vertex_offset, index_offset), shaded) = match draw.geometry {
            Geometry::Placed { vertices, indices, .. } => {
                self.flip_v = flip;
                let offsets = self.place(vertices, indices, (width, height), depth_map)?;
                (indices.len(), offsets, None)
            }
            Geometry::Shaded(shading) => {
                let tex0_name = draw.textures[0]
                    .as_ref()
                    .and_then(|t| t.replacement.as_ref())
                    .and_then(|m| m.source_path())
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .unwrap_or("");
                let tex0_hash = draw.textures[0]
                    .as_ref()
                    .and_then(|t| t.replacement.as_ref())
                    .map_or(0, |m| m.hash());
                let (staged, active_count) = self.stage_shading(
                    memory,
                    shading,
                    depth_map,
                    !translated_vertex,
                    (tex0_name, tex0_hash),
                )?;
                (active_count, (0, 0), Some(staged))
            }
        };

        let mut pbr_views = [self.blank.view; 3];
        let mut pbr_map_mask = 0u32;
        let mut tex0_is_hd = false;
        let mut tex0_dims = (64u32, 64u32);
        if let Some(bound0) = &draw.textures[0] {
            tex0_dims = (bound0.width.max(1), bound0.height.max(1));
            if let Some(mat0) = &bound0.replacement {
                if let Some(rep0) = self.replaced.get(&mat0.hash()) {
                    tex0_is_hd = true;
                    tex0_dims = (rep0.width.max(1), rep0.height.max(1));
                }
                static NO_CHORD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                let allow_chord = !*NO_CHORD.get_or_init(|| std::env::var_os("ZAKURO_PBR_NO_CHORD").is_some());
                if pbr_cfg.pbr_active() && allow_chord && bound0.drawn.is_none() {
                    if let Some(pbr) = mat0.pbr() {
                        let base_size = (bound0.width, bound0.height);
                        if let Some(nrm) = &pbr.normal {
                            if let Some((v, _)) = self.replacement(nrm, base_size) {
                                pbr_views[0] = v;
                                pbr_map_mask |= 2;
                            }
                        }
                        if let Some(orm) = &pbr.orm {
                            if let Some((v, _)) = self.replacement(orm, base_size) {
                                pbr_views[1] = v;
                                pbr_map_mask |= 4;
                            }
                        }
                        if let Some(emi) = &pbr.emissive {
                            if let Some((v, _)) = self.replacement(emi, base_size) {
                                pbr_views[2] = v;
                                pbr_map_mask |= 8;
                            }
                        }
                    }
                }
            }
        }
        let pbr_sampler = if (enabled & 1) != 0 { samplers[0] } else { self.default_sampler };

        let (pbr_sun_dir, pbr_is_indoor) = self.post_fx.live_pbr_light();
        let is_perspective_3d = matches!(draw.geometry, Geometry::Shaded(_))
            && self
                .post_fx
                .is_3d_world_pbr_draw(&self.shading.last, draw.lighting.is_some(), pbr_scene_mode);
        // Allow the same depth-writing, lit body parts as the tessellation pass.
        // No POM on moving characters. Keep the old path for other alpha draws.
        static PIT_MATERIAL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let pit_material = pit_surface && draw.lighting.is_some() && tess_proj_opt.is_some()
            && *PIT_MATERIAL.get_or_init(|| std::env::var_os("ZAKURO_NO_PIT_MATERIAL").is_none());
        let pbr_3d_active = pbr_cfg.pbr_active()
            && pbr_scene_mode != crate::PostFxSceneMode::Menu2d
            && is_top_3d_for_pbr
            && is_perspective_3d
            && depth.is_some()
            && has_proj_depth_for_pbr
            && !is_sky_like_for_pbr
            && (blend.is_none() || pit_material)
            && logic_op.is_none()
            && !is_non_pbr_tex
            && (enabled & 1) != 0
            && draw.textures[0].as_ref().is_some_and(|t| t.drawn.is_none());

        // Optional diagnostic dump of 3D HD texture paths actually rendered (for targeted CHORD PBR runs).
        if pbr_3d_active {
            static DUMP_USED: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
            if let Some(dump_path) = DUMP_USED.get_or_init(|| std::env::var_os("ZAKURO_DUMP_USED_TEXTURES").map(std::path::PathBuf::from)) {
                if let Some(path) = draw.textures[0].as_ref().and_then(|t| t.replacement.as_ref()).and_then(|m| m.source_path()) {
                    static LOGGED: std::sync::Mutex<Option<std::collections::HashSet<std::path::PathBuf>>> = std::sync::Mutex::new(None);
                    if let Ok(mut guard) = LOGGED.lock() {
                        let set = guard.get_or_insert_with(Default::default);
                        if set.insert(path.to_path_buf()) {
                            use std::io::Write;
                            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dump_path) {
                                let _ = writeln!(f, "{}", path.display());
                            }
                        }
                    }
                }
            }
        }

        let (pbr_vp_w, pbr_vp_h) = match draw.geometry {
            Geometry::Shaded(shading) => (shading.viewport.2, shading.viewport.3),
            Geometry::Placed { .. } => (width, height),
        };
        let pbr_scale = self.surfaces[color].scale as f32;
        let vp_w_px = (pbr_vp_w * pbr_scale).round().clamp(1.0, 65535.0) as u32;
        let vp_h_px = (pbr_vp_h * pbr_scale).round().clamp(1.0, 65535.0) as u32;
        let pbr_flag_bits = (pbr_3d_active as u32)
            | pbr_map_mask
            | ((draw.lighting.is_some() as u32) << 4)
            | ((pbr_is_indoor as u32) << 5)
            | ((blend.is_some() as u32) << 6)
            | ((tex0_is_hd as u32) << 7)
            | ((pit_material as u32) << 8);
        if pit_material && *TRACE_ROUND.get_or_init(|| false) {
            static SEEN_MAT: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<String>>> =
                std::sync::LazyLock::new(Default::default);
            let labels = draw.textures.iter().map(|t| t.as_ref().map(|v| {
                let name = v.replacement.as_ref().and_then(|m| m.source_path()).and_then(|p| p.file_name());
                format!("{}x{}:{name:?}",v.width,v.height)
            })).collect::<Vec<_>>();
            let msg = format!("PitPBR active={pbr_3d_active} mask={pbr_map_mask} blend={} units={enabled} {labels:?}",blend.is_some());
            if let Ok(mut seen) = SEEN_MAT.lock() {
                if seen.len() < 48 && seen.insert(msg.clone()) { log::info!(target:"zakuro_gpu::diag", "{msg}"); }
            }
        }
        let pbr_str = if pbr_3d_active { pbr_cfg.pbr_strength } else { 0.0 };
        let pbr_bump = if pbr_3d_active { pbr_cfg.pbr_bump_strength } else { 0.0 };
        // POM raymarching belongs strictly on static architecture (`draw.lighting.is_none()`):
        // lit 3D characters use tight anime UV atlases where POM smears adjacent pixels into dark lines!
        let pbr_pom = if pbr_3d_active && blend.is_none() && draw.lighting.is_none() {
            pbr_cfg.pbr_pom_strength
        } else {
            0.0
        };
        let pbr_top_aspect = crate::top_aspect();
        static ROUND_MARK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let tess_proj_mat = tess_proj_opt.unwrap_or([[0.0; 4]; 4]);
        let (tess_max_lvl, tess_alpha) = if tess_active {
            let (level, alpha) = pbr_cfg.tess_mode.shader_params();
            // The enhanced curve is Ultra-only. Balanced retains stock geometry.
            (level, if pit_surface && pbr_cfg.tess_mode == crate::MeshTessMode::Ultra { 0.78 } else { alpha })
        } else {
            (0.0, 0.0)
        };

        {
            let words = &mut self.uniforms.words;
            debug_assert_eq!(words.len(), UNIFORM_WORDS);
            let mut at = 0usize;
            for base in STAGE_REGISTERS {
                words[at..at + 8].copy_from_slice(&[r[base], r[base + 1], r[base + 2], r[base + 3], r[base + 4], 0, 0, 0]);
                at += 8;
            }
            words[at..at + 4].copy_from_slice(&[r[REG_UPDATE_BUFFER], r[REG_BUFFER_COLOR], r[REG_ALPHA_TEST], texture_config]);
            at += 4;
            for (unit, base) in TEXTURE_UNIT_BASES.into_iter().enumerate() {
                words[at..at + 4].copy_from_slice(&[r[base + 2], r[base], (direct >> unit) as u32 & 1, 0]);
                at += 4;
            }
            words[at..at + 4].copy_from_slice(&[depth_flags, draw.lighting.is_some() as u32, depth_map.scale.to_bits(), depth_map.offset.to_bits()]);
            debug_assert_eq!(at + 4, UNIFORM_HEADER_WORDS);
            let tail = [
                r[proctex::REG_CONFIG],
                r[proctex::REG_CONFIG + 1],
                r[proctex::REG_CONFIG + 2],
                r[proctex::REG_CONFIG + 3],
                r[proctex::REG_CONFIG + 4],
                r[proctex::REG_CONFIG + 5],
                0,
                0,
                r[fog::REG_COLOR],
                0,
                0,
                0,
                // pbr_params
                pbr_str.to_bits(),
                pbr_bump.to_bits(),
                pbr_pom.to_bits(),
                pbr_str.to_bits(),
                // pbr_flags
                pbr_flag_bits,
                tex0_dims.0,
                tex0_dims.1,
                (vp_w_px << 16) | vp_h_px,
                // pbr_light
                pbr_sun_dir[0].to_bits(),
                pbr_sun_dir[1].to_bits(),
                pbr_sun_dir[2].to_bits(),
                pbr_top_aspect.to_bits(),
                // tess_proj[0..4] + tess_params
                tess_proj_mat[0][0].to_bits(),
                tess_proj_mat[0][1].to_bits(),
                tess_proj_mat[0][2].to_bits(),
                tess_proj_mat[0][3].to_bits(),
                tess_proj_mat[1][0].to_bits(),
                tess_proj_mat[1][1].to_bits(),
                tess_proj_mat[1][2].to_bits(),
                tess_proj_mat[1][3].to_bits(),
                tess_proj_mat[2][0].to_bits(),
                tess_proj_mat[2][1].to_bits(),
                tess_proj_mat[2][2].to_bits(),
                tess_proj_mat[2][3].to_bits(),
                tess_proj_mat[3][0].to_bits(),
                tess_proj_mat[3][1].to_bits(),
                tess_proj_mat[3][2].to_bits(),
                tess_proj_mat[3][3].to_bits(),
                tess_max_lvl.to_bits(),
                (if *ROUND_MARK.get_or_init(|| std::env::var_os("ZAKURO_ROUND_MARK").is_some()) { -tess_alpha } else { tess_alpha }).to_bits(),
                0.02f32.to_bits(),
                0.28f32.to_bits(),
            ];
            match draw.lighting {
                Some(lighting) => {
                    words.truncate(UNIFORM_HEADER_WORDS);
                    lighting.pack(words);
                    debug_assert_eq!(words.len(), UNIFORM_TAIL_START);
                    words.extend_from_slice(&tail);
                    self.uniforms.words_lit_zeroed = false;
                }
                None => {
                    if !self.uniforms.words_lit_zeroed {
                        words[UNIFORM_HEADER_WORDS..UNIFORM_TAIL_START].fill(0);
                        self.uniforms.words_lit_zeroed = true;
                    }
                    words[UNIFORM_TAIL_START..UNIFORM_WORDS].copy_from_slice(&tail);
                }
            }
        }
        let uniform_offset = self.stage_uniforms()?;
        if self.timing.as_ref().is_some_and(|timing| timing.per_draw) {
            let surface = &self.surfaces[color];
            self.draw_class = (fragment[26] & 1)
                | (((fragment[28] & WRITES_DEPTH) != 0) as u32) << 1
                | (fragment[25] & 7) << 2
                | (((fragment[25] & 0x400) != 0) as u32) << 5
                | (fragment[27] & 1) << 6
                | (blend.is_some() as u32) << 7
                | ((surface.width / 8).min(255)) << 8
                | ((surface.height / 8).min(255)) << 16;
        }

        self.mark(Work::Draw, false);
        if self.uploads {
            self.end_rendering();
            self.barrier();
            self.uploads = false;
        }
        if real {
            if self.rendering != Some((color, depth)) {
                self.end_rendering();
                self.barrier();
                self.begin_rendering(color, depth);
            }
            if color_mask != 0 {
                self.surfaces[color].drew(rows);
                self.surfaces[color].guard_writes(memory);
                self.overdrawn(color, rows, depth);
            }
            if let Some(depth) = depth {
                if depth_write || (stencil_test && writable) {
                    self.surfaces[depth].drew(rows);
                    self.overdrawn(depth, rows, Some(color));
                    // only depth, which titles read to tell what is in view.
                    // Super Mario 3D Land reads small color buffers back on
                    // loading a course and stalls on what the GPU drew there,
                    // it goes on with them as memory holds them
                    self.surfaces[depth].guard(memory);
                    self.surfaces[depth].guard_writes(memory);
                }
            }
        }
        if twin {
            if color_mask != 0 {
                self.surfaces[color].twin_changed();
            }
            if let Some(depth) = depth.filter(|_| depth_write || (stencil_test && writable)) {
                self.surfaces[depth].twin_changed();
            }
        }

        // where the PICA's viewport puts clip space, for what the GPU
        // shades, the whole target for what the CPU placed on it
        let (x, y, viewport_width, viewport_height) = match draw.geometry {
            Geometry::Shaded(shading) => shading.viewport,
            Geometry::Placed { .. } => (0.0, 0.0, width, height),
        };
        let y = y + raise as f32;
        let cull = match draw.geometry {
            Geometry::Shaded(shading) if shading.cull == 1 => vk::CullModeFlags::FRONT,
            Geometry::Shaded(shading) if shading.cull != 0 => vk::CullModeFlags::BACK,
            _ => vk::CullModeFlags::NONE,
        };
        let scale = self.surfaces[color].scale;
        let viewport_at = |s: u32| vk::Viewport {
            x: x * s as f32,
            y: y * s as f32,
            width: viewport_width * s as f32,
            height: viewport_height * s as f32,
            min_depth: depth_range.0,
            max_depth: depth_range.1,
        };
        let scissor_at = |s: u32| vk::Rect2D {
            offset: vk::Offset2D { x: left * s as i32, y: bottom * s as i32 },
            extent: vk::Extent2D { width: (right - left) as u32 * s, height: (top - bottom) as u32 * s },
        };
        let recorded = Recorded {
            color,
            depth,
            pipeline,
            viewport: viewport_at(scale),
            scissor: scissor_at(scale),
            cull,
            // with the test off the PICA still writes depth, which Vulkan
            // only does while testing
            depth_test: depth.is_some() && (depth_test || depth_write),
            depth_compare,
            depth_write: depth.is_some() && depth_write,
            stencil_test,
            stencil: (r[REG_STENCIL_TEST], r[REG_STENCIL_OP]),
            writable,
            blend_constants: r[REG_BLEND_COLOR].to_le_bytes().map(|c| c as f32 / 255.0),
            blend,
            color_mask,
            logic_op,
            views,
            samplers,
            pbr_views,
            pbr_sampler,
            uniforms: uniform_offset,
            tables,
            shaded,
            translated_vertex,
            placed: (vertex_offset, index_offset),
            count: vertex_count as u32,
        };
        if real {
            let tests_depth = depth.is_some() && depth_test && depth_compare != vk::CompareOp::ALWAYS;
            let writes_3d_depth = depth.is_some() && depth_write;
            let is_top_3d = Self::is_top_3d_surface(&self.surfaces[color]);
            self.record(&recorded);
            if is_top_3d && (writes_3d_depth || tests_depth) {
                if let Some(d_idx) = depth {
                    let is_first_3d_draw = self.surfaces[color].depth_3d_draws == 0;
                    self.surfaces[color].depth_3d_draws = self.surfaces[color].depth_3d_draws.saturating_add(1);
                    let has_proj_depth = depth_map.w_buffer || depth_map.scale.abs() > 0.01;
                    let should_update = self.surfaces[color].paired_depth.is_none()
                        || (writes_3d_depth && has_proj_depth)
                        || (has_proj_depth && self.surfaces[color].paired_depth.is_some_and(|(_, dm, _)| !dm.w_buffer && dm.scale.abs() <= 0.01));
                    if should_update {
                        let rev = matches!(depth_compare, vk::CompareOp::GREATER | vk::CompareOp::GREATER_OR_EQUAL);
                        self.surfaces[color].paired_depth = Some((d_idx, depth_map, rev));
                    }
                    if writes_3d_depth && has_proj_depth {
                        if let (Geometry::Shaded(shading), Some(staged)) = (&draw.geometry, recorded.shaded) {
                            let vertex_module = match vertex {
                                VertexStage::Translated(m) if recorded.translated_vertex => Some(m),
                                _ => None,
                            };
                            let sun = draw.lighting.as_ref().and_then(|l| l.primary_sun());
                            let alpha_tested = (r[REG_ALPHA_TEST] & 1) != 0 && ((r[REG_ALPHA_TEST] >> 4) & 7) != 1;
                            self.record_shadow_draw(
                                is_first_3d_draw,
                                vertex_module,
                                shading.geometry.is_some(),
                                draw.lighting.is_some(),
                                sun,
                                blend.is_none() && color_mask != 0,
                                alpha_tested,
                                cull,
                                staged[2],
                                staged[3].0,
                                recorded.count,
                            );
                        }
                    }
                }
            }
        }
        if twin {
            let t_scale = self.surfaces[color].twin_scale;
            self.twin_draws.push(Recorded {
                viewport: viewport_at(t_scale),
                scissor: scissor_at(t_scale),
                views: twin_views,
                samplers: twin_samplers,
                ..recorded
            });
        }
        if replay_twin {
            let t_scale = self.surfaces[color].twin_scale;
            let uses_tables = draw.lighting.is_some() || draw.proctex || draw.fog;
            // Note: `stage_block` swaps freshly staged words into `self.shading.last`
            // (and leaves them in `last` on cache hit), so `self.shading.last` always
            // holds the exact shading block for the current draw.
            let base_shading = if delta.is_some() && recorded.shaded.is_some() {
                self.shading.last.clone()
            } else {
                Vec::new()
            };
            let slot = &mut self.replay_slots[self.replay_build];
            let base = slot.batch_base;
            let replay_rec = Recorded {
                viewport: viewport_at(t_scale),
                scissor: scissor_at(t_scale),
                views: twin_views,
                samplers: twin_samplers,
                uniforms: recorded.uniforms + base,
                tables: if uses_tables { recorded.tables + base } else { 0 },
                shaded: recorded.shaded.map(|s| s.map(|(off, len)| (off + base, len))),
                placed: if recorded.shaded.is_none() {
                    (recorded.placed.0 + base, recorded.placed.1 + base)
                } else {
                    (0, 0)
                },
                ..recorded
            };
            slot.batch_dirty = true;
            if color_mask != 0 {
                slot.bump_gen(color);
            }
            if let Some(d) = depth.filter(|_| depth_write || (stencil_test && writable)) {
                slot.bump_gen(d);
            }
            let unclipped = match draw.geometry {
                Geometry::Placed { unclipped, .. } => unclipped,
                Geometry::Shaded(_) => None,
            };
            let placed_lerp = if delta.is_some() && recorded.shaded.is_none() {
                if let Some(u) = unclipped.filter(|u| !u.all_inside && !u.shaded.is_empty()) {
                    let mut triangles = Vec::new();
                    Self::collect_unclipped_triangles(u, &mut triangles);
                    Some(PlacedLerp::Clipped {
                        before: Vec::new(),
                        now: u.shaded.to_vec(),
                        triangles,
                        viewport: u.viewport,
                        size: (width, height),
                        cull_mode: u.cull_mode,
                        depth_map,
                        flip,
                    })
                } else if !self.vertex_scratch.is_empty() {
                    if let Some(u) = unclipped {
                        self.replay_placed_now_shaded.clear();
                        self.replay_placed_now_shaded.extend_from_slice(u.shaded);
                        Self::collect_unclipped_triangles(u, &mut self.replay_placed_now_tris);
                    } else {
                        self.replay_placed_now_shaded.clear();
                        self.replay_placed_now_tris.clear();
                    }
                    Some(PlacedLerp::Direct {
                        before: Vec::new(),
                        now: self.vertex_scratch.clone(),
                        depth_map,
                    })
                } else {
                    None
                }
            } else {
                None
            };
            let op_idx = slot.ops.len();
            let wants_placed_before = placed_lerp.is_some();
            slot.ops.push(ReplayOp::Draw {
                recorded: replay_rec,
                delta,
                base_shading,
                placed_lerp,
            });
            if wants_placed_before {
                let (viewport, cull_mode) = unclipped.map_or(((0.0, 0.0, width, height), 0), |u| (u.viewport, u.cull_mode));
                self.replay_placed_pending = Some(ReplayPlacedPending {
                    slot_idx: self.replay_build,
                    op_idx,
                    flip,
                    viewport,
                    size: (width, height),
                    cull_mode,
                    depth_map,
                });
            }
        }
        Ok(())
    }

    /// records a draw, inside the rendering into its buffers or their twins.
    fn record(&mut self, recorded: &Recorded) {
        self.record_with_buffers(recorded, self.ring.buffer, self.ring.buffer, self.ring.buffer);
    }

    /// records a draw using `data_buf` for static staged data (fragment uniforms,
    /// tables, shader programs, vertex inputs), `shading_buf` for the vertex
    /// shading uniform block or placed vertices, and `index_buf` for indices.
    fn record_with_buffers(
        &mut self,
        recorded: &Recorded,
        data_buf: vk::Buffer,
        shading_buf: vk::Buffer,
        index_buf: vk::Buffer,
    ) {
        let r = recorded;
        let image_infos: [[vk::DescriptorImageInfo; 1]; 3] = std::array::from_fn(|unit| {
            [vk::DescriptorImageInfo::default()
                .sampler(r.samplers[unit])
                .image_view(r.views[unit])
                .image_layout(vk::ImageLayout::GENERAL)]
        });
        let pbr_image_infos: [[vk::DescriptorImageInfo; 1]; 3] = std::array::from_fn(|idx| {
            [vk::DescriptorImageInfo::default()
                .sampler(r.pbr_sampler)
                .image_view(r.pbr_views[idx])
                .image_layout(vk::ImageLayout::GENERAL)]
        });
        let uniform_info = [vk::DescriptorBufferInfo::default().buffer(data_buf).offset(r.uniforms).range(UNIFORM_SIZE)];
        let tables_info = [vk::DescriptorBufferInfo::default().buffer(data_buf).offset(r.tables).range(TABLES_SIZE)];
        let vertex_infos = r.shaded.map(|staged| {
            let mut idx = 0usize;
            staged.map(|(offset, range)| {
                let buf = if idx == 1 { shading_buf } else { data_buf };
                idx += 1;
                [vk::DescriptorBufferInfo::default().buffer(buf).offset(offset).range(range)]
            })
        });
        let mut wanted: [Option<PushedBinding>; GRAPHICS_BINDINGS] = [None; GRAPHICS_BINDINGS];
        for unit in 0..3 {
            wanted[unit] = Some(PushedBinding::Image(r.views[unit], r.samplers[unit]));
        }
        wanted[3] = Some(PushedBinding::Buffer(data_buf, r.uniforms, UNIFORM_SIZE));
        wanted[4] = Some(PushedBinding::Buffer(data_buf, r.tables, TABLES_SIZE));
        if let Some(staged) = r.shaded {
            if r.translated_vertex {
                wanted[7] = Some(PushedBinding::Buffer(data_buf, staged[2].0, staged[2].1));
                wanted[8] = Some(PushedBinding::Buffer(shading_buf, staged[1].0, staged[1].1));
            } else {
                wanted[5] = Some(PushedBinding::Buffer(data_buf, staged[0].0, staged[0].1));
                wanted[6] = Some(PushedBinding::Buffer(shading_buf, staged[1].0, staged[1].1));
                wanted[7] = Some(PushedBinding::Buffer(data_buf, staged[2].0, staged[2].1));
            }
        }
        for idx in 0..3 {
            wanted[9 + idx] = Some(PushedBinding::Image(r.pbr_views[idx], r.pbr_sampler));
        }
        let is_push = self.push.is_push();
        let any_changed = (0..GRAPHICS_BINDINGS).any(|b| wanted[b].is_some() && self.pushed_descriptors[b] != wanted[b]);
        let mut writes = [vk::WriteDescriptorSet::default(); GRAPHICS_BINDINGS];
        let mut count = 0usize;
        if any_changed {
            for b in 0..GRAPHICS_BINDINGS {
                let Some(binding) = wanted[b] else { continue };
                if is_push && self.pushed_descriptors[b] == Some(binding) {
                    continue;
                }
                writes[count] = match b {
                    0..=2 => vk::WriteDescriptorSet::default()
                        .dst_binding(b as u32)
                        .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                        .image_info(&image_infos[b]),
                    3 => vk::WriteDescriptorSet::default()
                        .dst_binding(3)
                        .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                        .buffer_info(&uniform_info),
                    4 => vk::WriteDescriptorSet::default()
                        .dst_binding(4)
                        .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                        .buffer_info(&tables_info),
                    5..=7 => vk::WriteDescriptorSet::default()
                        .dst_binding(b as u32)
                        .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                        .buffer_info(&vertex_infos.as_ref().unwrap()[b - 5]),
                    8 => vk::WriteDescriptorSet::default()
                        .dst_binding(8)
                        .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                        .buffer_info(&vertex_infos.as_ref().unwrap()[1]),
                    9..=11 => vk::WriteDescriptorSet::default()
                        .dst_binding(b as u32)
                        .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                        .image_info(&pbr_image_infos[b - 9]),
                    _ => unreachable!(),
                };
                count += 1;
            }
        }
        let writes = &writes[..count];
        if self.timing.as_ref().is_some_and(|timing| timing.per_draw) {
            self.mark(Work::Draw, true);
        }
        let draw_class = self.draw_class;
        let counted = self.timing.as_mut().and_then(|timing| {
            let (pool, classes) = timing.draw_counts.get_mut(&self.commands)?;
            ((classes.len() as u32) < TIMESTAMPS).then(|| {
                classes.push(draw_class);
                (*pool, classes.len() as u32 - 1)
            })
        });
        let commands = self.commands;
        let face = vk::StencilFaceFlags::FRONT_AND_BACK;
        let (test, op) = r.stencil;
        let stencil_op = |raw: u32| vk::StencilOp::from_raw((raw & 7) as i32);
        // SAFETY: recording inside rendering, with everything the draw
        // reads staged in the ring and every image in the general layout
        unsafe {
            let device = &self.device;
            let now = DrawState::of(r);
            // the pipeline and the state the draw before it in this command
            // buffer set stay set, what is the same is not set again
            let before = self.last_draw_state;
            if before.map(|(pipeline, _)| pipeline) != Some(r.pipeline) {
                device.cmd_bind_pipeline(commands, vk::PipelineBindPoint::GRAPHICS, r.pipeline);
            }
            let changed = |differs: fn(&DrawState, &DrawState) -> bool| before.is_none_or(|(_, last)| differs(&last, &now));
            if changed(|a, b| a.viewport != b.viewport) {
                device.cmd_set_viewport(commands, 0, &[r.viewport]);
            }
            if changed(|a, b| a.cull != b.cull) {
                match &self.extended_dynamic_state {
                    Some(eds) => eds.cmd_set_cull_mode(commands, r.cull),
                    None => device.cmd_set_cull_mode(commands, r.cull),
                }
            }
            if changed(|a, b| a.scissor != b.scissor) {
                device.cmd_set_scissor(commands, 0, &[r.scissor]);
            }
            if changed(|a, b| a.depth != b.depth) {
                match &self.extended_dynamic_state {
                    Some(eds) => {
                        eds.cmd_set_depth_test_enable(commands, r.depth_test);
                        eds.cmd_set_depth_compare_op(commands, r.depth_compare);
                        eds.cmd_set_depth_write_enable(commands, r.depth_write);
                    }
                    None => {
                        device.cmd_set_depth_test_enable(commands, r.depth_test);
                        device.cmd_set_depth_compare_op(commands, r.depth_compare);
                        device.cmd_set_depth_write_enable(commands, r.depth_write);
                    }
                }
            }
            if changed(|a, b| (a.stencil_test, a.stencil, a.writable) != (b.stencil_test, b.stencil, b.writable)) {
                match &self.extended_dynamic_state {
                    Some(eds) => {
                        eds.cmd_set_stencil_test_enable(commands, r.stencil_test);
                        eds.cmd_set_stencil_op(
                            commands,
                            face,
                            stencil_op(op),
                            stencil_op(op >> 8),
                            stencil_op(op >> 4),
                            COMPARES[((test >> 4) & 7) as usize],
                        );
                    }
                    None => {
                        device.cmd_set_stencil_test_enable(commands, r.stencil_test);
                        device.cmd_set_stencil_op(
                            commands,
                            face,
                            stencil_op(op),
                            stencil_op(op >> 8),
                            stencil_op(op >> 4),
                            COMPARES[((test >> 4) & 7) as usize],
                        );
                    }
                }
                device.cmd_set_stencil_compare_mask(commands, face, (test >> 24) & 0xFF);
                device.cmd_set_stencil_write_mask(commands, face, if r.writable { (test >> 8) & 0xFF } else { 0 });
                device.cmd_set_stencil_reference(commands, face, (test >> 16) & 0xFF);
            }
            if changed(|a, b| a.blend_constants != b.blend_constants) {
                device.cmd_set_blend_constants(commands, &r.blend_constants);
            }
            if let Some(state) = &self.blend_state {
                if changed(|a, b| (a.blend, a.color_mask) != (b.blend, b.color_mask)) {
                    state.cmd_set_color_blend_enable(commands, 0, &[r.blend.is_some().into()]);
                    state.cmd_set_color_blend_equation(commands, 0, &[blend_equation(r.blend.unwrap_or(0))]);
                    state.cmd_set_color_write_mask(commands, 0, &[vk::ColorComponentFlags::from_raw(r.color_mask)]);
                }
                if let Some(ops) = &self.logic_op_state {
                    if changed(|a, b| a.logic_op != b.logic_op) {
                        state.cmd_set_logic_op_enable(commands, r.logic_op.is_some());
                        ops.cmd_set_logic_op(commands, r.logic_op.map_or(vk::LogicOp::COPY, self::logic_op));
                    }
                }
            }
            self.last_draw_state = Some((r.pipeline, now));
            if !writes.is_empty() {
                if let Err(error) = self.push.push_or_bind(
                    device,
                    commands,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.layout,
                    self.set_layout,
                    writes,
                ) {
                    self.pushed_descriptors = [None; GRAPHICS_BINDINGS];
                    log::error!("failed to bind graphics descriptors: {error}");
                    return;
                }
                if is_push {
                    for b in 0..GRAPHICS_BINDINGS {
                        if wanted[b].is_some() {
                            self.pushed_descriptors[b] = wanted[b];
                        }
                    }
                } else {
                    self.pushed_descriptors = wanted;
                }
            }
            self.draws += 1;
            if let Some((pool, query)) = counted {
                device.cmd_begin_query(commands, pool, query, vk::QueryControlFlags::empty());
            }
            let index_offset = match r.shaded {
                Some(staged) => staged[3].0,
                None => {
                    device.cmd_bind_vertex_buffers(commands, 0, &[shading_buf], &[r.placed.0]);
                    r.placed.1
                }
            };
            debug_assert_eq!(index_offset % 4, 0);
            if index_offset % 4 == 0 {
                if self.bound_index_buffer != Some(index_buf) {
                    device.cmd_bind_index_buffer(commands, index_buf, 0, vk::IndexType::UINT32);
                    self.bound_index_buffer = Some(index_buf);
                }
                device.cmd_draw_indexed(commands, r.count, 1, (index_offset / 4) as u32, 0, 0);
            } else {
                device.cmd_bind_index_buffer(commands, index_buf, index_offset, vk::IndexType::UINT32);
                self.bound_index_buffer = None;
                device.cmd_draw_indexed(commands, r.count, 1, 0, 0, 0);
            }
            if let Some((pool, query)) = counted {
                device.cmd_end_query(commands, pool, query);
            }
        }
    }

    fn begin_rendering(&mut self, color: usize, depth: Option<usize>) {
        let (color_view, scale) = (self.surfaces[color].image.view, self.surfaces[color].scale);
        let depth_view = depth.map(|d| self.surfaces[d].image.view);
        self.begin_rendering_into(color, color_view, depth_view, scale);
        self.rendering = Some((color, depth));
    }

    /// begins rendering into views the size of a color surface at `scale`,
    /// its own image and its depth surface's or their twins.
    fn begin_rendering_into(&mut self, color: usize, color_view: vk::ImageView, depth_view: Option<vk::ImageView>, scale: u32) {
        self.renderings += 1;
        self.last_draw_state = None;
        let surface = &self.surfaces[color];
        let area = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: vk::Extent2D { width: surface.width * scale, height: surface.height * scale },
        };
        let attachment = |view: vk::ImageView| {
            vk::RenderingAttachmentInfo::default()
                .image_view(view)
                .image_layout(vk::ImageLayout::GENERAL)
                .load_op(vk::AttachmentLoadOp::LOAD)
                .store_op(vk::AttachmentStoreOp::STORE)
        };
        let colors = [attachment(color_view)];
        let depth_attachment = depth_view.map(attachment);
        let mut info = vk::RenderingInfo::default().render_area(area).layer_count(1).color_attachments(&colors);
        if let Some(depth_attachment) = &depth_attachment {
            info = info.depth_attachment(depth_attachment).stencil_attachment(depth_attachment);
        }
        // SAFETY: recording, outside rendering, with images in the general
        // layout
        self.unfenced = true;
        unsafe { self.cmd_begin_rendering(&info) };
    }

    /// runs what the batch recorded and writes everything it drew back to
    /// guest memory.
    pub(crate) fn flush<M: GpuMemory>(&mut self, memory: &mut M) -> Result<(), String> {
        let dirty: Vec<usize> = (0..self.surfaces.len()).filter(|&i| self.surfaces[i].dirty.is_some()).collect();
        crate::stats::write_back(crate::stats::BACK_FLUSH, dirty.len());
        self.write_back(memory, dirty)?;
        self.submit()?;
        self.wait()
    }

    /// lets go of what the GPU drew that guest memory lacks, memory having
    /// been put back as a saved state had it. each buffer takes memory's
    /// bytes at its next use.
    pub(crate) fn forget(&mut self) {
        if self.recording {
            self.end_rendering();
        }
        self.twin_draws.clear();
        self.pending_delta = None;
        self.replay_active = None;
        self.replay_batch = None;
        self.replay_placed_pending = None;
        self.twins = false;
        self.last_target = None;
        self.post_fx.clear_shadow_frame_all();
        self.reset_all_replay_slots();
        for surface in &mut self.surfaces {
            surface.untwin();
            surface.shadow.clear();
            surface.pixel = None;
            surface.dirty = None;
            surface.guarded = None;
            surface.write_guarded = None;
            surface.cleared = None;
            surface.stale = None;
            surface.checked = false;
            surface.replaced();
        }
    }

    /// makes guest memory right over a range something other than a draw
    /// is about to read or write, what the GPU drew there comes down, and
    /// the next draw looks at the memory again.
    pub(crate) fn sync<M: GpuMemory>(&mut self, memory: &mut M, addr: u32, len: u32) -> Result<(), String> {
        self.sync_where("memory", memory, addr, len, |_| true)
    }

    /// the same over the depth buffers alone, for the CPU reading where a
    /// depth buffer was drawn. the color buffers there it reads as memory
    /// holds them, see draw, even over memory a depth buffer had before.
    pub(crate) fn sync_depth<M: GpuMemory>(&mut self, memory: &mut M, addr: u32, len: u32) -> Result<(), String> {
        self.sync_where("depth", memory, addr, len, |surface| matches!(surface.kind, Kind::Depth(_)))
    }

    fn sync_where<M: GpuMemory>(
        &mut self,
        why: &str,
        memory: &mut M,
        addr: u32,
        len: u32,
        kept: impl Fn(&Surface) -> bool,
    ) -> Result<(), String> {
        let overlapping: Vec<usize> =
            (0..self.surfaces.len()).filter(|&i| kept(&self.surfaces[i]) && self.surfaces[i].overlaps(addr, len)).collect();
        let dirty: Vec<usize> = overlapping.iter().copied().filter(|&i| self.surfaces[i].dirty_overlaps(addr, len)).collect();
        static SKIP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let skip_sync = self.skip_screen_sync || *SKIP.get_or_init(|| std::env::var_os("ZAKURO_SKIP_SCREEN_SYNC").is_some());
        let skipped_screen_sync = why == "memory" && len == 0x5dc00 && skip_sync;
        let dirty: Vec<usize> = if skipped_screen_sync {
            dirty
                .into_iter()
                .filter(|&i| !matches!(self.surfaces[i].kind, Kind::Color(_)))
                .collect()
        } else {
            dirty
        };
        crate::stats::write_back(crate::stats::BACK_SYNC, dirty.len());
        if !dirty.is_empty() {
            static LOGGED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            if LOGGED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 40 == 0 {
                let what: Vec<String> =
                    dirty.iter().map(|&i| format!("{:08x} {}x{} {:?} tiled {}", self.surfaces[i].addr, self.surfaces[i].width, self.surfaces[i].height, self.surfaces[i].kind, self.surfaces[i].tiled)).collect();
                log::info!(target: "zakuro_gpu::diag", "{why} sync write-back for {addr:08x}+{len:x}: [{}]", what.join(", "));
            }
        }
        self.write_back(memory, dirty)?;
        let had_overlapping = !overlapping.is_empty();
        for i in overlapping {
            self.surfaces[i].checked = cfg!(target_os = "horizon");
        }
        if cfg!(target_os = "horizon") && had_overlapping {
            self.checked_epoch += 1;
        }
        Ok(())
    }

    /// a display transfer out of a buffer the GPU holds, one it drew or an
    /// earlier transfer wrote, done on the GPU, false when the input is
    /// anything else, for the CPU to do. the output stays on the GPU, and a
    /// copy of it heads for the host in the same batch, which goes to the
    /// GPU right away without waiting for it.
    pub(crate) fn display_transfer<M: GpuMemory>(&mut self, memory: &mut M, transfer: &Transfer) -> Result<bool, String> {
        let t = transfer;
        let input_kind = Kind::Color(t.input_format);
        let output_kind = Kind::Color(t.output_format);
        let output_size = (t.output_width, t.output_height);
        // a tiled output of part of a tile goes to the CPU, which leaves out
        // the pixels the layout puts past its end, as draws do
        let whole = t.output_width.is_multiple_of(8) && t.output_height.is_multiple_of(8);
        // flipped, an input shorter than the output fills the output's last
        // rows, which the CPU puts where they go
        let short = t.flip && t.copy.1 < t.output_height;
        if t.copy.0 == 0 || t.copy.1 == 0 || (t.output_tiled && !whole) || short {
            { transfer_refused(1, t); return Ok(false); }
        }
        // the input rows read, from the first, which can start some rows into
        // a buffer the GPU holds, titles draw both screens into one, a tiled
        // buffer a row of tiles at a time
        let tiled = !t.input_linear;
        let rows = t.copy.1 * t.scale.1;
        let step = if tiled { 8 } else { 1 };
        let step_bytes = step * t.input_width * input_kind.bytes();
        let row_in = |s: &Surface| {
            let offset = t.input.checked_sub(s.addr).filter(|offset| offset % step_bytes == 0)? / step_bytes * step;
            (offset + rows <= s.height).then_some(offset)
        };
        let Some((addr, input_size, row)) = self
            .surfaces
            .iter()
            .filter(|s| s.kind == input_kind && s.tiled == tiled && s.width == t.input_width)
            .filter_map(|s| Some((s, row_in(s)?)))
            .max_by_key(|&(s, row)| newest(s, (row, row + rows)))
            .map(|(s, row)| (s.addr, (s.width, s.height), row))
        else {
            { transfer_refused(2, t); return Ok(false); }
        };
        // rows read where the output goes, the CPU does in order. the rest
        // of the input's buffer can be under the output, Monster Hunter 3
        // Ultimate puts the bottom screen right before the rows it reads, and
        // the output drawn over them is the overdrawn below
        let row_bytes = (input_size.0 * input_kind.bytes()) as u64;
        let read_start = addr as u64 + row as u64 * row_bytes;
        let read_end = read_start + rows as u64 * row_bytes;
        let output_end = t.output as u64 + (t.output_width * t.output_height * output_kind.bytes()) as u64;
        if read_start < output_end && (t.output as u64) < read_end {
            { transfer_refused(3, t); return Ok(false); }
        }
        self.begin()?;
        // a flush looking one of them up drops what the other had checked
        let (source, target) = loop {
            // the rows it reads, what is drawn over the rest stays on the GPU
            let source = self.surface_rows(memory, addr, input_size, input_kind, tiled, Some((row, row + rows)))?;
            let target = self.surface(memory, t.output, output_size, output_kind, t.output_tiled)?;
            if self.surfaces[source].checked && self.surfaces[target].checked {
                break (source, target);
            }
        };
        // drawn scaled, every size and row is that many times more, and the
        // pixels averaged stay as many
        let s_scale = self.surfaces[source].scale;
        if s_scale != self.surfaces[target].scale {
            return Ok(false);
        }
        let constants_for = |scale: u32| -> [i32; 11] {
            let n = scale as i32;
            [
                t.copy.0 as i32 * n,
                t.copy.1 as i32 * n,
                // a flip turns the rows read over, not the whole input
                rows as i32 * n,
                t.output_height as i32 * n,
                t.scale.0 as i32,
                t.scale.1 as i32,
                t.flip as i32,
                format_index(t.input_format),
                format_index(t.output_format),
                row as i32 * n,
                input_size.1 as i32 * n,
            ]
        };
        let constants = constants_for(s_scale);
        let unscaled_constants = constants_for(1);
        // and in between, from the input's twin into the output's, which
        // holds what the output did before. For top-screen linear outputs
        // (`!output_tiled && output_height >= 400 && direct`), always keep
        // `twin_upright` synchronized even if one Stereo 3D eye had zero
        // moving draws so both eyes present at the same timestamp.
        let top_screen_out = !t.output_tiled && t.output_height >= 400 && self.direct;
        let source_replay_twinned = self.replay_slots[self.replay_build].is_twinned(source);
        let target_replay_twinned = self.replay_slots[self.replay_build].is_twinned(target);
        let replay_twinned = self.replay_mode
            && self.twins
            && !self.replay_slots[self.replay_build].overflowed
            && (source_replay_twinned || target_replay_twinned || top_screen_out);
        let replay_twinned = replay_twinned
            && match (|| -> Result<(), String> {
                if !source_replay_twinned {
                    self.replay_ensure_twin(source)?;
                }
                self.replay_ensure_twin(target)?;
                Ok(())
            })() {
                Ok(()) => true,
                Err(error) => {
                    log::error!("the GPU could not prepare replay transfer target, {error}");
                    self.replay_slots[self.replay_build].overflowed = true;
                    false
                }
            };
        let twinned = !self.replay_mode
            && self.twins
            && (self.surfaces[source].twinned || self.surfaces[target].twinned || top_screen_out);
        let twinned = twinned
            && match self.make_twin(target) {
                Ok(()) => true,
                Err(error) => {
                    log::error!("the GPU could not transfer the picture in between, {error}");
                    self.set_twins(false);
                    false
                }
            };
        let is_top_3d_source = !t.output_tiled && Self::is_top_3d_surface(&self.surfaces[source]);
        if is_top_3d_source && !self.surfaces[source].post_fx_applied && self.surfaces[source].depth_3d_draws >= 6 {
            if let Err(error) = self.apply_post_fx_surface(source, false, "display_transfer") {
                log::error!("3D post-fx failed: {error}");
            }
            if twinned && self.surfaces[source].twinned {
                if let Err(error) = self.apply_post_fx_surface(source, true, "display_transfer_twin") {
                    log::error!("3D post-fx (twin) failed: {error}");
                }
            }
        }
        if is_top_3d_source {
            self.post_fx.clear_shadow_frame_for_next_frame();
        }
        let views = (self.surfaces[source].image.view, self.surfaces[target].image.view);
        let size = (t.copy.0 * s_scale, t.copy.1 * s_scale);
        // a plain copy, rows turned over or not, as a blit, which the GPU's
        // texture and color paths do far faster than storage images
        // the picture in between the same way, from the input's twin into the
        // output's (make_twin gave the output one)
        let blitted = self.blit_transfer(source, target, unscaled_constants, t.copy, t.output_tiled, false);
        if !blitted {
            self.dispatch_transfer(views, constants, size)?;
        }
        if twinned {
            let twin_blitted = blitted && self.blit_transfer(source, target, unscaled_constants, t.copy, t.output_tiled, true);
            if !twin_blitted {
                let dst_scale = self.surfaces[target].twin_scale;
                let src_scale = if self.surfaces[source].twinned {
                    self.surfaces[source].twin_scale
                } else {
                    self.surfaces[source].scale
                };
                if src_scale != dst_scale {
                    self.make_twin(source)?;
                }
                let twin_constants = constants_for(dst_scale);
                let twin_size = (t.copy.0 * dst_scale, t.copy.1 * dst_scale);
                self.dispatch_transfer((self.surface_view(source, true), self.surface_view(target, true)), twin_constants, twin_size)?;
            }
            self.surfaces[target].twin_changed();
        }
        if replay_twinned {
            // If non-blit dispatch transfer needs matching scales between source and target,
            // ensure source's twin is initialized in the replay tape as well.
            if !blitted {
                let dst_scale = self.surfaces[target].twin_scale;
                let src_scale = if self.replay_slots[self.replay_build].is_twinned(source) {
                    self.surfaces[source].twin_scale
                } else {
                    self.surfaces[source].scale
                };
                if src_scale != dst_scale {
                    self.replay_ensure_twin(source)?;
                }
            }
            let make_upright = !t.output_tiled && self.direct;
            let slot = &mut self.replay_slots[self.replay_build];
            slot.ops.push(ReplayOp::DisplayTransfer {
                source,
                target,
                unscaled_constants,
                copy_size: t.copy,
                output_tiled: t.output_tiled,
                try_blit: blitted,
                make_upright,
            });
            slot.bump_gen(target);
            if make_upright {
                slot.has_upright = true;
            }
        }
        if is_top_3d_source {
            self.surfaces[source].post_fx_applied = false;
            self.surfaces[source].depth_3d_draws = 0;
        }
        self.surfaces[target].changed();
        self.surfaces[target].guard_writes(memory);
        self.overdrawn(target, (0, self.surfaces[target].height), None);
        if !self.direct {
            self.capture(target)?;
        }
        // turned upright for showing at any scale, at the console's own too
        // that beats the CPU waiting for the GPU and decoding the buffer.
        // a tiled output is never a screen buffer; keeping tiled-to-tiled
        // transfers in the active batch avoids extra queue submits and desktop
        // surface re-checks.
        if !t.output_tiled {
            self.capture_screen(target)?;
            if twinned && self.direct {
                self.upright_image(target, true)?;
            }
            self.submit()?;
        }
        Ok(true)
    }

    /// a display transfer that only copies, one rgba8 pixel to one, as a
    /// blit, the rows turned over as transfer.comp turns them. false, with
    /// nothing recorded, for anything else. ZAKURO_TRANSFER_BLIT=0 keeps
    /// every transfer on the shader.
    /// twin: between the twins of both, the picture in between.
    fn blit_transfer(&mut self, source: usize, target: usize, constants: [i32; 11], size: (u32, u32), output_tiled: bool, twin: bool) -> bool {
        if !*TRANSFER_BLIT.get_or_init(transfer_blit) {
            return false;
        }
        let [_, _, input_height, output_height, scale_x, scale_y, flip, input_format, output_format, source_row, source_height] = constants;
        // rgba8 to rgba8 copies every channel. into rgb8 the shader makes
        // alpha one, which nothing can see in a buffer in plain rows: the
        // screen shows rgb, memory keeps rgb, and the PICA reads such a
        // buffer only through another transfer, which makes alpha one again
        let formats = match (input_format, output_format) {
            (0, 0) => true,
            (0 | 1, 1) => !output_tiled,
            _ => false,
        };
        if (scale_x, scale_y) != (1, 1) || !formats || size.0 == 0 || size.1 == 0 {
            return false;
        }
        if source == target {
            return false;
        }
        if !matches!(self.surfaces[source].kind, Kind::Color(_)) || !matches!(self.surfaces[target].kind, Kind::Color(_)) {
            return false;
        }
        let (ns, nd) = match twin {
            false => (self.surfaces[source].scale as i32, self.surfaces[target].scale as i32),
            true => (
                if self.surfaces[source].twinned {
                    self.surfaces[source].twin_scale as i32
                } else {
                    self.surfaces[source].scale as i32
                },
                self.surfaces[target].twin_scale as i32,
            ),
        };
        if ns != nd && !self.blits {
            return false;
        }
        let (sw, sh) = (size.0 as i32 * ns, size.1 as i32 * ns);
        let (dw, dh) = (size.0 as i32 * nd, size.1 as i32 * nd);
        let (source_width, source_rows) = (self.surfaces[source].width as i32 * ns, self.surfaces[source].height as i32 * ns);
        let (target_width, target_rows) = (self.surfaces[target].width as i32 * nd, self.surfaces[target].height as i32 * nd);
        let (s_height, s_row, in_height) = (source_height * ns, source_row * ns, input_height * ns);
        let out_height = output_height * nd;
        // the source's image rows, its buffer row y at source_height - 1 -
        // (source_row + y), turned over, input_height - 1 - y
        let (source_y0, source_y1) = match flip != 0 {
            false => (s_height - s_row - sh, s_height - s_row),
            true => (s_height - s_row - in_height, s_height - s_row - in_height + sh),
        };
        let (target_y0, target_y1) = (out_height - dh, out_height);
        let inside = |y0: i32, y1: i32, rows: i32| y0 >= 0 && y1 <= rows && y0 < y1;
        if sw > source_width || dw > target_width || s_height > source_rows || out_height > target_rows {
            return false;
        }
        if !inside(source_y0, source_y1, source_rows) || !inside(target_y0, target_y1, target_rows) {
            return false;
        }
        // turned over, the target's rows go the other way
        let (target_y0, target_y1) = if flip != 0 { (target_y1, target_y0) } else { (target_y0, target_y1) };
        let layers = vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1);
        let region = vk::ImageBlit::default()
            .src_subresource(layers)
            .src_offsets([vk::Offset3D { x: 0, y: source_y0, z: 0 }, vk::Offset3D { x: sw, y: source_y1, z: 1 }])
            .dst_subresource(layers)
            .dst_offsets([vk::Offset3D { x: 0, y: target_y0, z: 0 }, vk::Offset3D { x: dw, y: target_y1, z: 1 }]);
        let filter = if ns == nd { vk::Filter::NEAREST } else { vk::Filter::LINEAR };
        self.end_rendering();
        self.barrier();
        let image = |s: &Surface| match &s.twin {
            Some(twin_image) if twin && s.twinned => twin_image.image,
            _ => s.image.image,
        };
        let (from, to) = (image(&self.surfaces[source]), image(&self.surfaces[target]));
        self.mark(Work::Transfer, false);
        // SAFETY: recording, outside rendering, both images made for
        // transfers and kept in the general layout, the regions inside them
        unsafe {
            self.device.cmd_blit_image(
                self.commands,
                from,
                vk::ImageLayout::GENERAL,
                to,
                vk::ImageLayout::GENERAL,
                &[region],
                filter,
            );
        }
        self.unfenced = true;
        self.mark(Work::Other, false);
        true
    }

    /// records the transfer shader going over size pixels, from one image
    /// to another, as the constants say.
    fn dispatch_transfer(&mut self, (source, target): (vk::ImageView, vk::ImageView), constants: [i32; 11], size: (u32, u32)) -> Result<(), String> {
        self.mark(Work::Barrier, false);
        let (layout, set_layout, pipeline) = self.transfer_pipeline()?;
        self.end_rendering();
        self.barrier();
        self.mark(Work::Transfer, false);
        let infos = [source, target].map(|view| [vk::DescriptorImageInfo::default().image_view(view).image_layout(vk::ImageLayout::GENERAL)]);
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&infos[0]),
            vk::WriteDescriptorSet::default()
                .dst_binding(1)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&infos[1]),
        ];
        let mut bytes = [0u8; 44];
        for (bytes, constant) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(constants) {
            *bytes = constant.to_le_bytes();
        }
        // SAFETY: recording, outside rendering, on images in the general
        // layout made for storage
        unsafe {
            self.last_draw_state = None;
            self.pushed_descriptors = [None; GRAPHICS_BINDINGS];
            self.device.cmd_bind_pipeline(self.commands, vk::PipelineBindPoint::COMPUTE, pipeline);
            self.push.push_or_bind(&self.device, self.commands, vk::PipelineBindPoint::COMPUTE, layout, set_layout, &writes)?;
            self.device.cmd_push_constants(self.commands, layout, vk::ShaderStageFlags::COMPUTE, 0, &bytes);
            self.unfenced = true;
        }
        // ZAKURO_TRANSFER_PROBE=1: one workgroup first, timed as a copy, to
        // tell a fixed cost from one per pixel
        static PROBE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *PROBE.get_or_init(|| std::env::var_os("ZAKURO_TRANSFER_PROBE").is_some()) {
            self.mark(Work::Copy, false);
            // SAFETY: as the dispatch below
            unsafe { self.device.cmd_dispatch(self.commands, 1, 1, 1) };
            self.mark(Work::Transfer, false);
        }
        // SAFETY: recording, outside rendering, the pipeline bound above
        unsafe { self.device.cmd_dispatch(self.commands, size.0.div_ceil(8), size.1.div_ceil(8), 1) };
        self.mark(Work::Other, false);
        Ok(())
    }

    /// the surface a texture is rows of, and the row it starts at, when
    /// they line up the way the PICA lays both out.
    /// a color buffer in its own format, or a depth buffer whose samples
    /// are as wide as the texture's pixels, d24s8 read as rgba8 or d24 as
    /// rgb8. a texture can reach past a color buffer's last row, as a
    /// texture's sides are powers of two and the buffer drawn into it need
    /// not be, Inazuma Eleven GO reads 800 rows drawn as 1024, one holding
    /// all of it goes first.
    fn texture_source(&self, texture: &DrawnTexture) -> Option<(usize, u32)> {
        let depth = match texture.format {
            ColorFormat::Rgba8 => Some(Kind::Depth(4)),
            ColorFormat::Rgb8 => Some(Kind::Depth(3)),
            _ => None,
        };
        let kinds = [Some(Kind::Color(texture.format)), depth];
        let tile_rows = 8 * texture.width * Kind::Color(texture.format).bytes();
        (0..self.surfaces.len())
            .filter_map(|i| {
                let s = &self.surfaces[i];
                if !(kinds.contains(&Some(s.kind)) && s.tiled && s.width == texture.width) {
                    return None;
                }
                let row = texture.addr.checked_sub(s.addr).filter(|offset| offset % tile_rows == 0)? / tile_rows * 8;
                let past = row + texture.height > s.height;
                (row < s.height && (!past || matches!(s.kind, Kind::Color(_)))).then_some((i, row))
            })
            .max_by_key(|&(i, row)| (row + texture.height <= self.surfaces[i].height, newest(&self.surfaces[i], (row, row + texture.height))))
    }

    /// whether the surface a texture is rows of holds all of its rows.
    pub(crate) fn covers(&self, texture: &DrawnTexture) -> bool {
        self.texture_source(texture).is_some_and(|(index, row)| row + texture.height <= self.surfaces[index].height)
    }

    /// whether a texture is rows of a surface the GPU drew and guest memory
    /// has not got back, which draw then copies on the GPU. rows a fill
    /// cleared of it hold what memory held then, when memory may have
    /// changed there since, or another surface drew over them, the texture
    /// comes from memory once what was drawn is written back.
    #[cfg(test)]
    pub(crate) fn holds(&self, texture: &DrawnTexture) -> bool {
        self.holds_surface(texture).is_some_and(|(index, _, _)| self.surfaces[index].dirty.is_some())
    }

    /// like `holds`, and also keeps a GPU copy when the surface was already
    /// written back to guest memory (`dirty == None`) while either carrying an
    /// active interpolated twin or rendering at an upscaled resolution
    /// (`scale > 1`), as long as its covered rows in guest memory remain
    /// unchanged since write-back. Without this, a self-sampling post-process
    /// pass after a sync falls back to a static 1x CPU texture upload of `now`,
    /// overwriting the interpolated twin with uninterpolated pixels and
    /// crushing upscaled 3D frames back down to 1x nearest-neighbor blocks.
    pub(crate) fn holds_in<M: GpuMemory>(&self, memory: &mut M, texture: &DrawnTexture) -> bool {
        let Some((index, row, _)) = self.holds_surface(texture) else { return false };
        let surface = &self.surfaces[index];
        if surface.dirty.is_some() {
            return true;
        }
        let has_twin = surface.twinned
            || (self.replay_mode
                && self.twins
                && !self.replay_slots[self.replay_build].overflowed
                && self.replay_slots[self.replay_build].is_twinned(index));
        if !has_twin && surface.scale <= 1 {
            return false;
        }
        let covered_rows = (surface.height - row).min(texture.height);
        if covered_rows == 0 {
            return false;
        }
        let row_bytes = surface.row_bytes();
        let len = (covered_rows * row_bytes) as usize;
        let at = surface.addr + row * row_bytes;
        let other_dirty = (0..self.surfaces.len())
            .any(|i| i != index && self.surfaces[i].dirty_overlaps(at, len as u32));
        if other_dirty {
            return false;
        }
        let start = (row * row_bytes) as usize;
        let span = start..start + len;
        match memory.slice(at, len) {
            Some(now) => surface.shadows(span, now),
            None => {
                let mut buf = vec![0u8; len];
                memory.read(at, &mut buf);
                surface.shadows(span, &buf)
            }
        }
    }

    fn holds_surface(&self, texture: &DrawnTexture) -> Option<(usize, u32, bool)> {
        let (index, row) = self.texture_source(texture)?;
        let surface = &self.surfaces[index];
        let changed = surface.cleared.is_some_and(|(from, to)| {
            let (from, to) = (from.max(row), to.min(row + texture.height));
            let at = surface.addr + from * surface.row_bytes();
            from < to
                && (!surface.checked
                    || (0..self.surfaces.len()).any(|i| i != index && self.surfaces[i].dirty_overlaps(at, (to - from) * surface.row_bytes())))
        });
        // nor where a fill wrote over what it drew
        let row_bytes = surface.row_bytes();
        let stale = surface.stale.is_some_and(|(from, to)| from < (row + texture.height) * row_bytes && row * row_bytes < to);
        (!changed && !stale).then_some((index, row, surface.dirty.is_some()))
    }

    /// the image of a texture copied from the surface it is part of, copied
    /// again whenever the surface changed. a texture reaching past the
    /// surface's last row has the rows past it as memory holds them. a twin
    /// one is copied from the surface's twin, when it has one.
    fn copy_texture(&mut self, texture: &DrawnTexture, bound: &BoundTexture, twin: bool) -> Result<vk::ImageView, String> {
        let (source, row) = self.texture_source(texture).ok_or("the buffer a texture was drawn into is gone")?;
        let twin = twin && self.surfaces[source].twinned;
        let generation = match twin {
            true => self.surfaces[source].twin_generation,
            false => self.surfaces[source].generation,
        };
        let rows = (self.surfaces[source].height - row).min(texture.height);
        let memory = if rows < texture.height {
            if bound.texels.len() != (texture.width * texture.height) as usize {
                return Err("a texture reaching past the buffer drawn into it came without its texels".to_owned());
            }
            Some(bound.texels.clone())
        } else {
            None
        };
        let s_scale = if twin { self.surfaces[source].twin_scale } else { self.surfaces[source].scale };
        let copy_key = (*texture, s_scale);
        let batch = self.batch;
        {
            static LOG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            if *LOG.get_or_init(|| std::env::var_os("ZAKURO_COPY_LOG").is_some()) {
                use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
                static N: AtomicU64 = AtomicU64::new(0);
                if N.fetch_add(1, Relaxed) % 200 == 0 {
                    let cached = self.copies(twin).get(&copy_key).map(|copy| (copy.surface, copy.generation));
                    let surface = &self.surfaces[source];
                    log::info!(
                        target: "zakuro_gpu::diag",
                        "copy_texture: tex {:08x} {}x{} {:?} <- surface {} addr {:08x} {}x{} kind {:?} tiled {} row {} rows {} generation {} cached {:?}",
                        texture.addr, texture.width, texture.height, texture.format, source, surface.addr, surface.width, surface.height,
                        surface.kind, surface.tiled, row, rows, generation, cached
                    );
                }
            }
        }
        if let Some(copy) = self.copies(twin).get_mut(&copy_key) {
            let same_memory = match (&copy.memory, &memory) {
                (Some(kept), Some(now)) => Arc::ptr_eq(kept, now),
                (kept, now) => kept.is_none() && now.is_none(),
            };
            if copy.surface == source && copy.generation == generation && same_memory {
                copy.used = batch;
                return Ok(copy.image.view);
            }
        }
        // marked only here: a copy kept from before records nothing, and
        // marking it put what the GPU did next (the draw's own work) under
        // copies
        self.mark(Work::Copy, false);
        if !self.copies(twin).contains_key(&copy_key) {
            let usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::TRANSFER_DST;
            self.end_rendering();
            let image = self.image(texture.width * s_scale, texture.height * s_scale, COLOR_FORMAT, usage, vk::ImageAspectFlags::COLOR)?;
            self.copies(twin).insert(copy_key, Copied { image, surface: source, generation, memory: None, used: batch });
        }
        let (view, image) = (self.copies(twin)[&copy_key].image.view, self.copies(twin)[&copy_key].image.image);
        if memory.is_some() {
            // the rows past the surface as memory has them, scaled up, the
            // copy's rows run as memory's do
            self.texture(bound)?;
            let key = Arc::as_ptr(&bound.texels) as *const u8 as usize;
            let from = self.textures.get(&key).ok_or("a texture reaching past the buffer drawn into it was not uploaded")?.image.image;
            self.end_rendering();
            self.barrier();
            let n = s_scale;
            let rect = |n: u32| {
                let (width, top, bottom) = ((texture.width * n) as i32, (rows * n) as i32, (texture.height * n) as i32);
                [vk::Offset3D { x: 0, y: top, z: 0 }, vk::Offset3D { x: width, y: bottom, z: 1 }]
            };
            let layers = vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1);
            let region = [vk::ImageBlit::default().src_subresource(layers).src_offsets(rect(1)).dst_subresource(layers).dst_offsets(rect(n))];
            // SAFETY: recording, outside rendering, between two color images
            // in the general layout made for transfers, both their size
            unsafe {
                self.unfenced = true;
                self.device.cmd_blit_image(
                    self.commands,
                    from,
                    vk::ImageLayout::GENERAL,
                    image,
                    vk::ImageLayout::GENERAL,
                    &region,
                    vk::Filter::NEAREST,
                )
            };
        }
        if let Kind::Depth(bytes) = self.surfaces[source].kind {
            self.copy_depth(source, row, bytes, view, texture, twin)?;
        } else {
            // the texture's rows run top first, the surface's bottom first,
            // so the copy flips them, and its pixels round to the format as
            // memory would have them
            let mut format = format_index(texture.format);
            // ZAKURO_COPY_ALPHA1=1: a snapshot of the scene target is read as a format with
            // no alpha, so its alpha is 1 (a test for the translucent Pit's grey)
            static ALPHA1: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            if *ALPHA1.get_or_init(|| std::env::var_os("ZAKURO_COPY_ALPHA1").is_some()) && texture.format == ColorFormat::Rgba8 && texture.width >= 128 {
                format = format_index(ColorFormat::Rgb8);
            }
            let n = s_scale;
            let (width, height) = ((texture.width * n) as i32, (rows * n) as i32);
            let (row, source_height) = ((row * n) as i32, (self.surfaces[source].height * n) as i32);
            let constants = [width, height, height, height, 1, 1, 1, format, format, row, source_height];
            // rgba8 rounds to nothing, a blit turning the rows over copies
            // it the same, far faster than the shader's storage images: the
            // surface's rows source_height - row - height up, into the copy
            // from its row height down
            let (surface_width, top) = ((self.surfaces[source].width * n) as i32, source_height - row);
            let blit = format == 0 && width <= surface_width && top - height >= 0 && top <= source_height && height > 0 && width > 0;
            if blit && *TRANSFER_BLIT.get_or_init(transfer_blit) {
                let from = match &self.surfaces[source].twin {
                    Some(twin_image) if twin && self.surfaces[source].twinned => twin_image.image,
                    _ => self.surfaces[source].image.image,
                };
                let layers = vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1);
                let region = vk::ImageBlit::default()
                    .src_subresource(layers)
                    .src_offsets([vk::Offset3D { x: 0, y: top - height, z: 0 }, vk::Offset3D { x: width, y: top, z: 1 }])
                    .dst_subresource(layers)
                    .dst_offsets([vk::Offset3D { x: 0, y: height, z: 0 }, vk::Offset3D { x: width, y: 0, z: 1 }]);
                self.end_rendering();
                self.barrier();
                self.mark(Work::Snapshot, false);
                // SAFETY: recording, outside rendering, both color images in
                // the general layout made for transfers, the regions inside
                unsafe {
                    self.device.cmd_blit_image(self.commands, from, vk::ImageLayout::GENERAL, image, vk::ImageLayout::GENERAL, &[region], vk::Filter::NEAREST);
                }
                self.unfenced = true;
                self.mark(Work::Copy, false);
            } else {
                let from = self.surface_view(source, twin);
                self.dispatch_transfer((from, view), constants, (texture.width * n, rows * n))?;
            }
        }
        self.uploads = true;
        if let Some(copy) = self.copies(twin).get_mut(&copy_key) {
            copy.surface = source;
            copy.generation = generation;
            copy.memory = memory;
            copy.used = batch;
        }
        Ok(view)
    }

    /// the surface a texture can be sampled straight out of, with no copy:
    /// all of an rgba8 color surface (whose copy rounds to nothing) that the
    /// draw does not draw into. its image is the copy turned upside down,
    /// and what it holds is what a copy made now would: every change of
    /// target ends the rendering behind a barrier, so whatever drew into it
    /// is done, and twin draws replay in order before anything else writes
    /// the twins. ZAKURO_DIRECT_TEXTURES=0 copies them as before.
    fn direct_source(&self, texture: &DrawnTexture, target: usize) -> Option<usize> {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let on = *ON.get_or_init(|| {
            std::env::var("ZAKURO_DIRECT_TEXTURES").map_or(true, |v| v != "0") && std::env::var_os("ZAKURO_COPY_ALPHA1").is_none()
        });
        if !on || texture.format != ColorFormat::Rgba8 {
            return None;
        }
        let (source, row) = self.texture_source(texture)?;
        let surface = &self.surfaces[source];
        let allow_self = super::feedback_loop();
        (row == 0 && (source != target || allow_self) && surface.kind == Kind::Color(ColorFormat::Rgba8) && surface.width == texture.width && surface.height == texture.height)
            .then_some(source)
    }

    /// the textures copied from surfaces, or from their twins.
    fn copies(&mut self, twin: bool) -> &mut QuickMap<(DrawnTexture, u32), Copied> {
        match twin {
            true => &mut self.twin_copies,
            false => &mut self.copies,
        }
    }

    /// a surface's image, or its twin's.
    fn surface_view(&self, index: usize, twin: bool) -> vk::ImageView {
        let surface = &self.surfaces[index];
        match &surface.twin {
            Some(image) if twin && surface.twinned => image.view,
            _ => surface.image.view,
        }
    }

    /// records a texture read out of a depth surface, its depth and stencil
    /// copied into a buffer and then made into the colors their bytes read
    /// as, or out of its twin.
    #[allow(clippy::too_many_arguments)]
    fn copy_depth(&mut self, source: usize, row: u32, bytes: u32, view: vk::ImageView, texture: &DrawnTexture, twin: bool) -> Result<(), String> {
        let n = if twin && self.surfaces[source].twinned {
            self.surfaces[source].twin_scale
        } else {
            self.surfaces[source].scale
        };
        let (width, height) = (self.surfaces[source].width * n, self.surfaces[source].height * n);
        let pixels = (width * height) as u64;
        let samples = self.samples(pixels * 5)?;
        let (layout, set_layout, pipeline) = self.depth_pipeline()?;
        self.end_rendering();
        self.barrier();
        self.mark(Work::Depth, false);
        let extent = vk::Extent3D { width, height, depth: 1 };
        let region = |offset: u64, aspect: vk::ImageAspectFlags| {
            vk::BufferImageCopy::default()
                .buffer_offset(offset)
                .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(aspect).layer_count(1))
                .image_extent(extent)
        };
        let regions = [region(0, vk::ImageAspectFlags::DEPTH), region(pixels * 4, vk::ImageAspectFlags::STENCIL)];
        let depths = [vk::DescriptorBufferInfo::default().buffer(samples).offset(0).range(pixels * 4)];
        let stencils = [vk::DescriptorBufferInfo::default().buffer(samples).offset(pixels * 4).range(pixels.next_multiple_of(4))];
        let target = [vk::DescriptorImageInfo::default().image_view(view).image_layout(vk::ImageLayout::GENERAL)];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .buffer_info(&depths),
            vk::WriteDescriptorSet::default()
                .dst_binding(1)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .buffer_info(&stencils),
            vk::WriteDescriptorSet::default()
                .dst_binding(2)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&target),
        ];
        let (texture_width, texture_height) = (texture.width * n, texture.height * n);
        let floats = self.depth_format == FLOAT_DEPTH_FORMAT;
        let constants = [texture_width as i32, texture_height as i32, width as i32, height as i32, (row * n) as i32, (bytes == 4) as i32, floats as i32];
        let constants: Vec<u8> = constants.iter().flat_map(|c| c.to_le_bytes()).collect();
        // SAFETY: recording, outside rendering, from a depth image in the
        // general layout into a buffer big enough for both aspects, then a
        // barrier before the shader reads it
        unsafe {
            let surface = &self.surfaces[source];
            let image = match &surface.twin {
                Some(image) if twin && surface.twinned => image.image,
                _ => surface.image.image,
            };
            self.unfenced = true;
            self.device.cmd_copy_image_to_buffer(self.commands, image, vk::ImageLayout::GENERAL, samples, &regions);
            self.barrier();
            self.last_draw_state = None;
            self.pushed_descriptors = [None; GRAPHICS_BINDINGS];
            self.device.cmd_bind_pipeline(self.commands, vk::PipelineBindPoint::COMPUTE, pipeline);
            self.push.push_or_bind(&self.device, self.commands, vk::PipelineBindPoint::COMPUTE, layout, set_layout, &writes)?;
            self.device.cmd_push_constants(self.commands, layout, vk::ShaderStageFlags::COMPUTE, 0, &constants);
            self.unfenced = true;
            self.device.cmd_dispatch(self.commands, texture_width.div_ceil(8), texture_height.div_ceil(8), 1);
        }
        Ok(())
    }

    /// records a copy of a surface for the host to read later.
    fn capture(&mut self, index: usize) -> Result<(), String> {
        self.mark(Work::Capture, false);
        let (width, height) = (self.surfaces[index].width, self.surfaces[index].height);
        let size = (width * height * 4) as u64;
        if self.surfaces[index].capture.is_none() {
            let buffer = self.buffer(size, vk::BufferUsageFlags::TRANSFER_DST, true)?;
            self.surfaces[index].capture = Some(Capture { buffer, batch: 0, current: false, watched: false, pictures: VecDeque::new() });
        }
        self.end_rendering();
        self.barrier();
        if self.surfaces[index].scale > 1 {
            self.blit(index, false);
            self.barrier();
        }
        let batch = self.batch;
        let surface = &mut self.surfaces[index];
        let source = surface.native.as_ref().unwrap_or(&surface.image).image;
        let Some(capture) = surface.capture.as_mut() else { unreachable!("made above") };
        let region = [vk::BufferImageCopy::default()
            .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1))
            .image_extent(vk::Extent3D { width, height, depth: 1 })];
        let to_host = [vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
            .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::HOST)
            .dst_access_mask(vk::AccessFlags2::HOST_READ)];
        // SAFETY: recording, outside rendering, into a buffer the size of
        // the image, which the host reads only once this batch is done
        unsafe {
            self.unfenced = true;
            self.device.cmd_copy_image_to_buffer(self.commands, source, vk::ImageLayout::GENERAL, capture.buffer.buffer, &region);
            Self::pipeline_barrier2(&self.device, self.sync2.as_ref(), self.commands, &vk::DependencyInfo::default().memory_barriers(&to_host));
        }
        capture.batch = batch;
        capture.current = true;
        Ok(())
    }

    /// records a copy of a scaled surface turned upright, for showing it.
    fn capture_screen(&mut self, index: usize) -> Result<(), String> {
        if self.direct {
            return self.upright_image(index, false);
        }
        self.mark(Work::Capture, false);
        // a row of the surface is a column of the screen
        let s_scale = self.surfaces[index].scale;
        let (width, height) = (self.surfaces[index].height * s_scale, self.surfaces[index].width * s_scale);
        let size = (width * height * 4) as u64;
        if self.surfaces[index].screen.is_none() {
            let buffer = self.buffer(size, vk::BufferUsageFlags::STORAGE_BUFFER, true)?;
            self.surfaces[index].screen = Some(Capture { buffer, batch: 0, current: false, watched: false, pictures: VecDeque::new() });
        }
        let (layout, set_layout, pipeline) = self.upright_pipeline()?;
        self.end_rendering();
        self.barrier();
        let batch = self.batch;
        let surface = &mut self.surfaces[index];
        let Some(screen) = surface.screen.as_mut() else { unreachable!("made above") };
        let source = [vk::DescriptorImageInfo::default().image_view(surface.image.view).image_layout(vk::ImageLayout::GENERAL)];
        let pixels = [vk::DescriptorBufferInfo::default().buffer(screen.buffer.buffer).offset(0).range(size)];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&source),
            vk::WriteDescriptorSet::default()
                .dst_binding(1)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .buffer_info(&pixels),
        ];
        let constants: Vec<u8> = [width as i32, height as i32].iter().flat_map(|c| c.to_le_bytes()).collect();
        let to_host = [vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
            .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::HOST)
            .dst_access_mask(vk::AccessFlags2::HOST_READ)];
        // SAFETY: recording, outside rendering, from an image in the general
        // layout into a buffer the size of the screen, which the host reads
        // only once this batch is done
        unsafe {
            self.last_draw_state = None;
            self.pushed_descriptors = [None; GRAPHICS_BINDINGS];
            self.device.cmd_bind_pipeline(self.commands, vk::PipelineBindPoint::COMPUTE, pipeline);
            self.push.push_or_bind(&self.device, self.commands, vk::PipelineBindPoint::COMPUTE, layout, set_layout, &writes)?;
            self.device.cmd_push_constants(self.commands, layout, vk::ShaderStageFlags::COMPUTE, 0, &constants);
            self.unfenced = true;
            self.device.cmd_dispatch(self.commands, width.div_ceil(8), height.div_ceil(8), 1);
            Self::pipeline_barrier2(&self.device, self.sync2.as_ref(), self.commands, &vk::DependencyInfo::default().memory_barriers(&to_host));
        }
        screen.batch = batch;
        screen.current = true;
        Ok(())
    }

    /// records a surface turned upright into the image a presenter sharing
    /// the device draws it from, or its twin into the twin's. the batch's
    /// first barrier waits for the presents submitted before, which may
    /// still read the image.
    fn upright_image(&mut self, index: usize, twin: bool) -> Result<(), String> {
        self.mark(Work::Capture, false);
        // a row of the surface is a column of the screen
        let s_scale = if twin { self.surfaces[index].twin_scale } else { self.surfaces[index].scale };
        let (width, height) = (self.surfaces[index].height * s_scale, self.surfaces[index].width * s_scale);
        let made = match twin {
            true => self.surfaces[index].twin_upright.is_some(),
            false => self.surfaces[index].upright.is_some(),
        };
        if !made {
            let usage = vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::SAMPLED;
            self.end_rendering();
            let image = self.image(width, height, COLOR_FORMAT, usage, vk::ImageAspectFlags::COLOR)?;
            let upright = Some(Upright { image, batch: 0, replay_gen: 0, current: false });
            match twin {
                true => self.surfaces[index].twin_upright = upright,
                false => self.surfaces[index].upright = upright,
            }
        }
        let (layout, set_layout, pipeline) = self.upright_image_pipeline()?;
        self.end_rendering();
        self.barrier();
        let batch = self.batch;
        let replay_gen = if twin && self.replaying { self.replay_gen } else { 0 };
        let from = self.surface_view(index, twin);
        let surface = &mut self.surfaces[index];
        let upright = match twin {
            true => surface.twin_upright.as_mut(),
            false => surface.upright.as_mut(),
        };
        let Some(upright) = upright else { unreachable!("made above") };
        upright.batch = batch;
        upright.replay_gen = replay_gen;
        upright.current = true;
        let source = [vk::DescriptorImageInfo::default().image_view(from).image_layout(vk::ImageLayout::GENERAL)];
        let target = [vk::DescriptorImageInfo::default().image_view(upright.image.view).image_layout(vk::ImageLayout::GENERAL)];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&source),
            vk::WriteDescriptorSet::default()
                .dst_binding(1)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .image_info(&target),
        ];
        let constants: Vec<u8> = [width as i32, height as i32].iter().flat_map(|c| c.to_le_bytes()).collect();
        // SAFETY: recording, outside rendering, between two images in the
        // general layout, the presenter reads the target only in a later
        // submission, behind a barrier of its own
        unsafe {
            self.last_draw_state = None;
            self.pushed_descriptors = [None; GRAPHICS_BINDINGS];
            self.device.cmd_bind_pipeline(self.commands, vk::PipelineBindPoint::COMPUTE, pipeline);
            self.push.push_or_bind(&self.device, self.commands, vk::PipelineBindPoint::COMPUTE, layout, set_layout, &writes)?;
            self.device.cmd_push_constants(self.commands, layout, vk::ShaderStageFlags::COMPUTE, 0, &constants);
            self.unfenced = true;
            self.device.cmd_dispatch(self.commands, width.div_ceil(8), height.div_ceil(8), 1);
        }
        Ok(())
    }

    /// whether screens are shown straight from images on the GPU.
    pub(crate) fn direct(&self) -> bool {
        self.direct
    }

    /// the image a screen's picture, or the picture in between, is upright
    /// in, read back, and its width. it waits for the GPU.
    pub(crate) fn upright_pixels(&mut self, screen: ScreenRef, twin: bool) -> Result<(Vec<u8>, u32), String> {
        let (row_pixels, rows) = screen.size;
        let index = self.surfaces.iter().position(|s| s.addr == screen.addr && s.width == row_pixels && s.height == rows).ok_or("no surface")?;
        let upright = match twin {
            true => self.surfaces[index]
                .twin_upright
                .as_ref()
                .filter(|upright| {
                    upright.batch == screen.batch
                        || (self.replay_batch.is_some()
                            && ((self.replay_gen != 0 && upright.replay_gen == self.replay_gen)
                                || self.replay_batch == Some(upright.batch)))
                }),
            false => self.surfaces[index].upright.as_ref(),
        };
        let image = upright.ok_or("nothing upright")?.image.image;
        let s_scale = if twin { self.surfaces[index].twin_scale } else { self.surfaces[index].scale };
        let (width, height) = (rows * s_scale, row_pixels * s_scale);
        let buffer = self.buffer(u64::from(width * height * 4), vk::BufferUsageFlags::TRANSFER_DST, true)?;
        self.begin()?;
        self.end_rendering();
        self.unfenced = true;
        self.barrier();
        let region = vk::BufferImageCopy::default()
            .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1))
            .image_extent(vk::Extent3D { width, height, depth: 1 });
        let to_host = [vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
            .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::HOST)
            .dst_access_mask(vk::AccessFlags2::HOST_READ)];
        // SAFETY: recording, outside rendering, into a buffer the image fits
        unsafe {
            self.device.cmd_copy_image_to_buffer(self.commands, image, vk::ImageLayout::GENERAL, buffer.buffer, &[region]);
            self.cmd_pipeline_barrier2(&vk::DependencyInfo::default().memory_barriers(&to_host));
        }
        self.submit()?;
        self.wait()?;
        // SAFETY: the GPU is done with the buffer, which is mapped and goes
        // right after
        unsafe {
            if buffer.incoherent {
                let range = [vk::MappedMemoryRange::default().memory(buffer.memory).offset(0).size(vk::WHOLE_SIZE)];
                self.device.invalidate_mapped_memory_ranges(&range).map_err(vk_error("invalidate memory"))?;
            }
            let pixels = std::slice::from_raw_parts(buffer.mapped, (width * height * 4) as usize).to_vec();
            self.device.destroy_buffer(buffer.buffer, None);
            self.device.free_memory(buffer.memory, None);
            Ok((pixels, width))
        }
    }

    /// the image a screen's picture is upright in, for a presenter sharing
    /// the device, and where the screen's pixels lie in it. none once a later
    /// picture took its image. the batch that drew it goes to the GPU first,
    /// so it runs before whatever the presenter submits next.
    pub(crate) fn screen_image(&mut self, screen: ScreenRef) -> Result<Option<crate::GpuScreen>, String> {
        self.upright_screen(screen, false)
    }

    /// a screen's picture or the picture in between, upright RGBA the way
    /// the screen shows it, and the scale it is at, read back from the GPU,
    /// which it waits for.
    pub(crate) fn upright_picture(&mut self, screen: ScreenRef, between: bool) -> Option<Picture> {
        let (row_pixels, rows) = screen.size;
        let s_scale = self
            .surfaces
            .iter()
            .find(|s| s.addr == screen.addr && s.width == row_pixels && s.height == rows)
            .map_or_else(
                || if between { self.surface_twin_scale(self.scale) } else { self.scale },
                |s| if between { s.twin_scale } else { s.scale },
            );
        let (pixels, _) = self.upright_pixels(screen, between).ok()?;
        Some((crop(Arc::new(pixels), screen, s_scale), s_scale))
    }

    /// the image the picture in between a screen's picture and the one
    /// before is upright in, as screen_image has the screen's own, none
    /// when the transfer that left it left none.
    pub(crate) fn between_image(&mut self, screen: ScreenRef) -> Result<Option<crate::GpuScreen>, String> {
        self.upright_screen(screen, true)
    }

    fn upright_screen(&mut self, screen: ScreenRef, twin: bool) -> Result<Option<crate::GpuScreen>, String> {
        if !self.direct {
            return Ok(None);
        }
        let (row_pixels, rows) = screen.size;
        let found = self.surfaces.iter().position(|s| {
            s.addr == screen.addr && s.width == row_pixels && s.height == rows && s.kind == Kind::Color(screen.format) && !s.tiled
        });
        let Some(index) = found else { return Ok(None) };
        let upright = match twin {
            true => self.surfaces[index].twin_upright.as_ref(),
            false => self.surfaces[index].upright.as_ref(),
        };
        let Some(upright) = upright.filter(|upright| upright.batch == screen.batch) else {
            return Ok(None);
        };
        let view = upright.image.view;
        if screen.batch >= self.batch {
            self.submit()?;
        }
        // the rows of the surface the screen shows are columns of the upright
        // picture, the pixels of each run down it from the bottom of a row
        let scale = if twin { self.surfaces[index].twin_scale } else { self.surfaces[index].scale };
        let (first, count) = screen.rows;
        let (width, height) = ((rows * scale) as f32, (row_pixels * scale) as f32);
        let (left, right) = ((first * scale) as f32, ((first + count) * scale) as f32);
        let (top, bottom) = (((row_pixels - screen.columns) * scale) as f32, (row_pixels * scale) as f32);
        Ok(Some(crate::GpuScreen {
            view,
            area: [left / width, top / height, (right - left) / width, (bottom - top) / height],
            bounds: [(left + 0.5) / width, (top + 0.5) / height, (right - 0.5) / width, (bottom - 0.5) / height],
        }))
    }

    /// ensures a surface's twin image is allocated and records its initial clear
    /// or snapshot into the currently recording arbitrary-t replay slot.
    fn replay_ensure_twin(&mut self, index: usize) -> Result<(), String> {
        let slot_idx = self.replay_build;
        if self.replay_slots[slot_idx].is_twinned(index) {
            return Ok(());
        }
        let (real_width, real_height, width, height, kind) = {
            let s = &self.surfaces[index];
            (s.width * s.scale, s.height * s.scale, s.width * s.twin_scale, s.height * s.twin_scale, s.kind)
        };
        if self.surfaces[index].twin.is_none() {
            let (format, usage, aspect) = surface_image(
                kind,
                self.depth_format,
                self.depth_samples || self.depth_post_fx_sampled,
            );
            let image = self.image(width, height, format, usage, aspect)?;
            self.surfaces[index].twin = Some(image);
        }
        static TWIN_CLEAR: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let twin_clear = *TWIN_CLEAR.get_or_init(|| std::env::var("ZAKURO_TWIN_CLEAR").map_or(true, |v| v != "0"));
        let cleared_to = self.surfaces[index]
            .cleared_to
            .filter(|&(generation, _)| twin_clear && generation == self.surfaces[index].generation)
            .map(|(_, value)| value);
        let init_index = if cleared_to.is_none() {
            self.begin()?;
            self.end_rendering();
            let init_idx = self.replay_slots[slot_idx].twin_init_count(index);
            if init_idx >= self.surfaces[index].twin_init[slot_idx].len() {
                let (format, usage, aspect) = surface_image(
                    kind,
                    self.depth_format,
                    self.depth_samples || self.depth_post_fx_sampled,
                );
                let init_img = self.image(width, height, format, usage, aspect)?;
                self.surfaces[index].twin_init[slot_idx].push(init_img);
            }
            self.mark(Work::Twin, false);
            self.barrier();
            let s = &self.surfaces[index];
            let init_img = &s.twin_init[slot_idx][init_idx];
            let aspect = match kind {
                Kind::Color(_) => vk::ImageAspectFlags::COLOR,
                Kind::Depth(_) => vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL,
            };
            let layers = vk::ImageSubresourceLayers::default().aspect_mask(aspect).layer_count(1);
            let region = [vk::ImageCopy::default()
                .src_subresource(layers)
                .dst_subresource(layers)
                .extent(vk::Extent3D { width, height, depth: 1 })];
            let blit_region = [vk::ImageBlit::default()
                .src_subresource(layers)
                .src_offsets([vk::Offset3D::default(), vk::Offset3D { x: real_width as i32, y: real_height as i32, z: 1 }])
                .dst_subresource(layers)
                .dst_offsets([vk::Offset3D::default(), vk::Offset3D { x: width as i32, y: height as i32, z: 1 }])];
            let blit_filter = match kind {
                Kind::Color(_) => vk::Filter::LINEAR,
                Kind::Depth(_) => vk::Filter::NEAREST,
            };
            // SAFETY: recording, outside rendering, both images in general layout
            unsafe {
                self.unfenced = true;
                if (real_width, real_height) == (width, height) {
                    self.device.cmd_copy_image(
                        self.commands,
                        s.image.image,
                        vk::ImageLayout::GENERAL,
                        init_img.image,
                        vk::ImageLayout::GENERAL,
                        &region,
                    );
                } else {
                    self.device.cmd_blit_image(
                        self.commands,
                        s.image.image,
                        vk::ImageLayout::GENERAL,
                        init_img.image,
                        vk::ImageLayout::GENERAL,
                        &blit_region,
                        blit_filter,
                    );
                }
            }
            self.uploads = true;
            self.replay_slots[slot_idx].record_twin_init(index, init_idx + 1);
            Some(init_idx)
        } else {
            None
        };
        let slot = &mut self.replay_slots[slot_idx];
        slot.ops.push(ReplayOp::InitTwin { surface: index, cleared_to, init_index });
        slot.mark_twinned(index);
        Ok(())
    }

    /// records a copy-texture operation for `replay_mode` without touching the
    /// live `twin_copies` image contents during emulation.
    fn replay_record_copy_texture(
        &mut self,
        texture: &DrawnTexture,
        bound: &BoundTexture,
        fallback_real_view: vk::ImageView,
    ) -> Result<vk::ImageView, String> {
        let (source, row) = self.texture_source(texture).ok_or("the buffer a texture was drawn into is gone")?;
        let slot_idx = self.replay_build;
        if !self.replay_slots[slot_idx].is_twinned(source) {
            return Ok(fallback_real_view);
        }
        let rows = (self.surfaces[source].height - row).min(texture.height);
        let s_scale = self.surfaces[source].twin_scale;
        let copy_key = (*texture, s_scale);
        let batch = self.batch;
        if !self.twin_copies.contains_key(&copy_key) {
            let usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::TRANSFER_DST;
            self.end_rendering();
            let image = self.image(texture.width * s_scale, texture.height * s_scale, COLOR_FORMAT, usage, vk::ImageAspectFlags::COLOR)?;
            self.twin_copies.insert(copy_key, Copied { image, surface: source, generation: 0, memory: None, used: batch });
        }
        if let Some(copy) = self.twin_copies.get_mut(&copy_key) {
            copy.used = batch;
        }
        let view = self.twin_copies[&copy_key].image.view;
        let gen = self.replay_slots[slot_idx].surface_gen(source);
        if self.replay_slots[slot_idx].copied_gen.get(&copy_key) == Some(&(source, gen)) {
            return Ok(view);
        }
        let memory_image = if rows < texture.height {
            if bound.texels.len() != (texture.width * texture.height) as usize {
                return Err("a texture reaching past the buffer drawn into it came without its texels".to_owned());
            }
            self.texture(bound)?;
            let key = Arc::as_ptr(&bound.texels) as *const u8 as usize;
            let from = self.textures.get(&key).ok_or("a texture reaching past the buffer drawn into it was not uploaded")?.image.image;
            Some(from)
        } else {
            None
        };
        let slot = &mut self.replay_slots[slot_idx];
        slot.copied_gen.insert(copy_key, (source, gen));
        slot.ops.push(ReplayOp::CopyTexture {
            source,
            row,
            rows,
            texture: *texture,
            copy_key,
            memory_image,
        });
        Ok(view)
    }

    /// copies the current batch's staged ring slice into the active build
    /// slot's device-local replay buffer right before submitting the batch.
    fn replay_flush_ring_copy(&mut self) -> Result<(), String> {
        let slot_idx = self.replay_build;
        let copy_len = self.used;
        if copy_len == 0 || self.replay_slots[slot_idx].overflowed {
            self.replay_slots[slot_idx].batch_dirty = false;
            return Ok(());
        }
        let batch_base = self.replay_slots[slot_idx].batch_base;
        if batch_base + copy_len > REPLAY_BUFFER_SIZE {
            self.replay_slots[slot_idx].overflowed = true;
            self.replay_slots[slot_idx].batch_dirty = false;
            return Ok(());
        }
        if self.replay_slots[slot_idx].buffer.is_none() {
            let usage = vk::BufferUsageFlags::TRANSFER_DST
                | vk::BufferUsageFlags::VERTEX_BUFFER
                | vk::BufferUsageFlags::INDEX_BUFFER
                | vk::BufferUsageFlags::UNIFORM_BUFFER
                | vk::BufferUsageFlags::STORAGE_BUFFER;
            // SAFETY: plain device-local buffer creation on our device
            let local = unsafe {
                let buffer = self
                    .device
                    .create_buffer(&vk::BufferCreateInfo::default().size(REPLAY_BUFFER_SIZE).usage(usage).sharing_mode(vk::SharingMode::EXCLUSIVE), None)
                    .map_err(vk_error("create replay buffer"))?;
                let requirements = self.device.get_buffer_memory_requirements(buffer);
                let (memory, _) = match self.allocate(requirements, vk::MemoryPropertyFlags::DEVICE_LOCAL) {
                    Ok(allocated) => allocated,
                    Err(error) => {
                        self.device.destroy_buffer(buffer, None);
                        return Err(error);
                    }
                };
                if let Err(error) = self.device.bind_buffer_memory(buffer, memory, 0).map_err(vk_error("bind replay buffer")) {
                    self.device.destroy_buffer(buffer, None);
                    self.device.free_memory(memory, None);
                    return Err(error);
                }
                Local { buffer, memory, size: REPLAY_BUFFER_SIZE }
            };
            self.replay_slots[slot_idx].buffer = Some(local);
        }
        let dst = self.replay_slots[slot_idx].buffer.as_ref().expect("allocated above").buffer;
        let region = [vk::BufferCopy::default().src_offset(0).dst_offset(batch_base).size(copy_len)];
        // SAFETY: recording, outside rendering, src and dst within bounds
        unsafe {
            self.device.cmd_copy_buffer(self.commands, self.ring.buffer, dst, &region);
            self.unfenced = true;
        }
        let slot = &mut self.replay_slots[slot_idx];
        slot.used = (batch_base + copy_len).next_multiple_of(256);
        slot.batch_base = slot.used;
        slot.batch_dirty = false;
        slot.last_batch = Some(self.batch);
        Ok(())
    }

    /// promotes the just-completed 30 Hz frame's replay tape to active and
    /// prepares the alternate slot for recording the next 30 Hz frame.
    pub(crate) fn commit_replay_frame(&mut self) -> bool {
        if !self.replay_mode || !self.direct {
            return false;
        }
        if self.recording && self.replay_slots[self.replay_build].batch_dirty {
            if let Err(error) = self.submit() {
                log::error!("the GPU could not finish a replay tape batch, {error}");
                self.discard_replay_frame();
                return false;
            }
        }
        let build = self.replay_build;
        let ready = !self.replay_slots[build].overflowed
            && self.replay_slots[build].has_upright
            && self.replay_slots[build].buffer.is_some();
        if !ready {
            self.discard_replay_frame();
            return false;
        }
        self.replay_active = Some(build);
        self.replay_build = (build + 1) % self.replay_slots.len();
        let next = self.replay_build;
        if let Some(batch) = self.replay_slots[next].last_batch.take() {
            if batch < self.batch {
                let _ = self.wait_for(batch);
            }
        }
        self.replay_slots[next].reset_recording();
        true
    }

    /// clears all replay tapes (e.g. across a camera cut or menu).
    pub(crate) fn discard_replay_frame(&mut self) {
        if self.recording {
            self.end_rendering();
        }
        self.replay_active = None;
        self.replay_batch = None;
        self.replay_placed_pending = None;
        self.reset_all_replay_slots();
    }

    /// replays the active 30 Hz frame's twin tape at interpolation fraction `t`
    /// (`0.0..=1.0`), producing fresh upright screen images ready for presentation.
    pub(crate) fn replay_between(&mut self, t: f32) -> Result<bool, String> {
        if !self.replay_mode || !self.direct {
            return Ok(false);
        }
        let Some(slot_idx) = self.replay_active else {
            return Ok(false);
        };
        if self.replay_slots[slot_idx].overflowed
            || !self.replay_slots[slot_idx].has_upright
            || self.replay_slots[slot_idx].buffer.is_none()
        {
            return Ok(false);
        }
        // Finish any partial emulation batch first so replay gets a clean command buffer
        // without interfering with the alternate build slot.
        let probe = crate::stats::probe_start();
        if self.recording {
            self.submit()?;
        }
        crate::stats::probe(crate::stats::P_RP_BEGIN, probe);
        let t = t.clamp(0.0, 1.0);
        self.replaying = true;
        let ops = std::mem::take(&mut self.replay_slots[slot_idx].ops);
        let result = self.replay_between_ops(slot_idx, &ops, t);
        self.replay_slots[slot_idx].ops = ops;
        self.replaying = false;
        result
    }

    fn replay_between_ops(&mut self, slot_idx: usize, ops: &[ReplayOp], t: f32) -> Result<bool, String> {
        let Some(slot_buf) = self.replay_slots[slot_idx].buffer.as_ref().map(|b| b.buffer) else {
            return Ok(false);
        };
        self.replay_gen = self.replay_gen.wrapping_add(1).max(1);
        let probe = crate::stats::probe_start();
        // Pre-touch all HD replacement textures referenced by this replay tape
        // with the current batch before any mid-replay `submit()` can run.
        if !self.replaced_by_view.is_empty() {
            for op in ops {
                if let ReplayOp::Draw { recorded, .. } = op {
                    for view in recorded.views.into_iter().chain(recorded.pbr_views) {
                        if let Some(&hash) = self.replaced_by_view.get(&view) {
                            if let Some(replaced) = self.replaced.get_mut(&hash) {
                                replaced.used = self.batch;
                            }
                        }
                    }
                }
            }
        }
        for surface in &mut self.surfaces {
            surface.twinned = false;
        }
        self.begin()?;
        crate::stats::probe(crate::stats::P_RP_BEGIN, probe);
        let mut into: Option<(usize, Option<usize>)> = None;
        let close_pass = |this: &mut Self, into: &mut Option<(usize, Option<usize>)>| {
            if into.take().is_some() {
                // SAFETY: begun below in this command buffer
                unsafe { this.cmd_end_rendering() };
                this.unfenced = true;
                this.barrier();
            }
        };

        for op in ops {
            let _probe = crate::stats::ProbeGuard::new(match op {
                ReplayOp::InitTwin { .. } => crate::stats::P_RP_TWIN,
                ReplayOp::Draw { .. } => crate::stats::P_RP_DRAW,
                ReplayOp::DisplayTransfer { .. } => crate::stats::P_RP_XFER,
                _ => crate::stats::P_RP_OTHER,
            });
            match op {
                ReplayOp::InitTwin { surface, cleared_to, init_index } => {
                    close_pass(self, &mut into);
                    let index = *surface;
                    let (width, height, kind) = {
                        let s = &self.surfaces[index];
                        (s.width * s.twin_scale, s.height * s.twin_scale, s.kind)
                    };
                    let Some(twin) = self.surfaces[index].twin.as_ref().map(|img| img.image) else {
                        continue;
                    };
                    self.mark(Work::Twin, false);
                    self.barrier();
                    let aspect = match kind {
                        Kind::Color(_) => vk::ImageAspectFlags::COLOR,
                        Kind::Depth(_) => vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL,
                    };
                    let range = [vk::ImageSubresourceRange::default().aspect_mask(aspect).level_count(1).layer_count(1)];
                    let layers = vk::ImageSubresourceLayers::default().aspect_mask(aspect).layer_count(1);
                    let region = [vk::ImageCopy::default()
                        .src_subresource(layers)
                        .dst_subresource(layers)
                        .extent(vk::Extent3D { width, height, depth: 1 })];
                    if cleared_to.is_some() {
                        crate::stats::probe_count(crate::stats::P_TWIN_CLEARS, 1);
                    } else {
                        crate::stats::probe_count(crate::stats::P_TWIN_COPIES, 1);
                        crate::stats::probe_count(crate::stats::P_TWIN_MPIX, width as u64 * height as u64);
                    }
                    // SAFETY: recording, outside rendering, images in general layout
                    unsafe {
                        self.unfenced = true;
                        match (cleared_to, kind) {
                            (Some(value), Kind::Color(_)) => {
                                self.device.cmd_clear_color_image(self.commands, twin, vk::ImageLayout::GENERAL, &value.color, &range);
                            }
                            (Some(value), Kind::Depth(_)) => {
                                self.device.cmd_clear_depth_stencil_image(self.commands, twin, vk::ImageLayout::GENERAL, &value.depth_stencil, &range);
                            }
                            (None, _) => {
                                if let Some(init_img) = init_index.and_then(|i| self.surfaces[index].twin_init[slot_idx].get(i)) {
                                    self.device.cmd_copy_image(
                                        self.commands,
                                        init_img.image,
                                        vk::ImageLayout::GENERAL,
                                        twin,
                                        vk::ImageLayout::GENERAL,
                                        &region,
                                    );
                                }
                            }
                        }
                    }
                    self.surfaces[index].twinned = true;
                    self.surfaces[index].twin_changed();
                    self.barrier();
                }
                ReplayOp::ClearRows { surface, rows, pixel, pixel_len } => {
                    close_pass(self, &mut into);
                    let index = *surface;
                    if self.surfaces[index].twinned {
                        self.barrier();
                        let twin_scale = self.surfaces[index].twin_scale;
                        self.clear_rows_of(index, self.surface_view(index, true), *rows, &pixel[..*pixel_len as usize], twin_scale);
                        self.surfaces[index].twin_changed();
                        self.barrier();
                    }
                }
                ReplayOp::CopyTexture { source, row, rows, texture, copy_key, memory_image } => {
                    close_pass(self, &mut into);
                    let Some((view, image)) = self.twin_copies.get(copy_key).map(|c| (c.image.view, c.image.image)) else {
                        continue;
                    };
                    if let Some(copy) = self.twin_copies.get_mut(copy_key) {
                        copy.used = self.batch;
                    }
                    let s_scale = self.surfaces[*source].twin_scale;
                    if let Some(from_mem) = *memory_image {
                        self.barrier();
                        let n = s_scale;
                        let rect = |n: u32| {
                            let (width, top, bottom) = ((texture.width * n) as i32, (*rows * n) as i32, (texture.height * n) as i32);
                            [vk::Offset3D { x: 0, y: top, z: 0 }, vk::Offset3D { x: width, y: bottom, z: 1 }]
                        };
                        let layers = vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1);
                        let region = [vk::ImageBlit::default().src_subresource(layers).src_offsets(rect(1)).dst_subresource(layers).dst_offsets(rect(n))];
                        // SAFETY: recording, outside rendering, images in general layout
                        unsafe {
                            self.unfenced = true;
                            self.device.cmd_blit_image(
                                self.commands,
                                from_mem,
                                vk::ImageLayout::GENERAL,
                                image,
                                vk::ImageLayout::GENERAL,
                                &region,
                                vk::Filter::NEAREST,
                            );
                        }
                    }
                    if let Kind::Depth(bytes) = self.surfaces[*source].kind {
                        self.copy_depth(*source, *row, bytes, view, texture, true)?;
                    } else {
                        let format = format_index(texture.format);
                        let n = s_scale;
                        let (width, height) = ((texture.width * n) as i32, (*rows * n) as i32);
                        let (row_s, source_height) = ((*row * n) as i32, (self.surfaces[*source].height * n) as i32);
                        let constants = [width, height, height, height, 1, 1, 1, format, format, row_s, source_height];
                        let (surface_width, top) = ((self.surfaces[*source].width * n) as i32, source_height - row_s);
                        let blit = format == 0 && width <= surface_width && top - height >= 0 && top <= source_height && height > 0 && width > 0;
                        if blit && *TRANSFER_BLIT.get_or_init(transfer_blit) {
                            let from = match &self.surfaces[*source].twin {
                                Some(twin_image) if self.surfaces[*source].twinned => twin_image.image,
                                _ => self.surfaces[*source].image.image,
                            };
                            let layers = vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1);
                            let region = vk::ImageBlit::default()
                                .src_subresource(layers)
                                .src_offsets([vk::Offset3D { x: 0, y: top - height, z: 0 }, vk::Offset3D { x: width, y: top, z: 1 }])
                                .dst_subresource(layers)
                                .dst_offsets([vk::Offset3D { x: 0, y: height, z: 0 }, vk::Offset3D { x: width, y: 0, z: 1 }]);
                            self.barrier();
                            // SAFETY: recording, outside rendering, images in general layout
                            unsafe {
                                self.device.cmd_blit_image(self.commands, from, vk::ImageLayout::GENERAL, image, vk::ImageLayout::GENERAL, &[region], vk::Filter::NEAREST);
                                self.unfenced = true;
                            }
                        } else {
                            let from = self.surface_view(*source, true);
                            self.dispatch_transfer((from, view), constants, (texture.width * n, *rows * n))?;
                        }
                    }
                    self.barrier();
                }
                ReplayOp::Draw { recorded, delta, base_shading, placed_lerp } => {
                    // the draws' time apart from the twins' restores, when timed
                    self.mark(Work::Draw, false);
                    if self.used > self.ring_flush() {
                        if *crate::stats::PROBE_ON {
                            crate::stats::PROBE[crate::stats::P_RP_MID].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        }
                        if self.ring_target_size < RING_MAX {
                            self.ring_target_size = (self.ring_target_size * 2).min(RING_MAX);
                        }
                        close_pass(self, &mut into);
                        self.submit()?;
                        self.begin()?;
                    }
                    if !self.replaced_by_view.is_empty() {
                        for view in recorded.views {
                            if let Some(&hash) = self.replaced_by_view.get(&view) {
                                if let Some(replaced) = self.replaced.get_mut(&hash) {
                                    replaced.used = self.batch;
                                }
                            }
                        }
                    }
                    let buffers = (recorded.color, recorded.depth);
                    if into != Some(buffers) {
                        close_pass(self, &mut into);
                        let twin = |index: usize| self.surfaces[index].twin.as_ref().map(|twin| twin.view);
                        let Some(color_view) = twin(recorded.color) else { continue };
                        let depth_view = match recorded.depth {
                            Some(index) => match twin(index) {
                                Some(view) => Some(view),
                                None => continue,
                            },
                            None => None,
                        };
                        let twin_scale = self.surfaces[recorded.color].twin_scale;
                        self.begin_rendering_into(recorded.color, color_view, depth_view, twin_scale);
                        into = Some(buffers);
                    }
                    let mut draw_rec = *recorded;
                    let (shading_buf, index_buf) = if let (Some(delta), Some(mut staged)) = (delta.as_ref(), draw_rec.shaded) {
                        if !base_shading.is_empty() {
                            let size = (base_shading.len() * 4) as u64;
                            let mut block = std::mem::take(&mut self.shading);
                            block.words.clear();
                            block.words.extend_from_slice(base_shading);
                            delta.apply_words(&mut block.words, t);
                            let offset = self.stage_block(&mut block, size, self.storage_alignment.max(self.uniform_alignment));
                            self.shading = block;
                            staged[1].0 = offset?;
                            draw_rec.shaded = Some(staged);
                            (self.ring.buffer, slot_buf)
                        } else {
                            (slot_buf, slot_buf)
                        }
                    } else if draw_rec.shaded.is_none() {
                        match placed_lerp.as_ref() {
                            Some(PlacedLerp::Direct { before: before_verts, now: now_verts, depth_map })
                                if !before_verts.is_empty() && before_verts.len() == now_verts.len() =>
                            {
                                let vertex_bytes = (now_verts.len() * VERTEX_SIZE) as u64;
                                let vertex_offset = self.stage(vertex_bytes, 16)?;
                                let mut made = std::mem::take(&mut self.vertex_scratch);
                                made.clear();
                                made.extend(before_verts.iter().zip(now_verts.iter()).map(|(b, n)| {
                                    let mut v = *n;
                                    for i in 0..4 {
                                        v[i] = b[i] + (n[i] - b[i]) * t;
                                    }
                                    // Recompute perspective-correct depth from interpolated (clip_z, w)
                                    // rather than linearly lerping screen-space depth.
                                    v[14] = if v[3].abs() >= 1e-8 {
                                        if depth_map.w_buffer {
                                            (-v[2] / v[3]) * depth_map.scale + depth_map.offset
                                        } else {
                                            v[2] / v[3]
                                        }
                                    } else {
                                        b[14] + (n[14] - b[14]) * t
                                    };
                                    v
                                }));
                                let staging = self.ring(vertex_offset, vertex_bytes);
                                // SAFETY: the staging buffer was sized for `vertex_bytes`.
                                unsafe {
                                    std::ptr::copy_nonoverlapping(
                                        made.as_ptr() as *const u8,
                                        staging.as_mut_ptr(),
                                        vertex_bytes as usize,
                                    );
                                }
                                self.vertex_scratch = made;
                                draw_rec.placed.0 = vertex_offset;
                                (self.ring.buffer, slot_buf)
                            }
                            Some(PlacedLerp::Clipped {
                                before,
                                now,
                                triangles,
                                viewport,
                                size,
                                cull_mode,
                                depth_map,
                                flip,
                            }) if !before.is_empty() && before.len() == now.len() => {
                                let mut verts = std::mem::take(&mut self.replay_clip_verts);
                                verts.clear();
                                verts.reserve(now.len());
                                for (b, n) in before.iter().zip(now.iter()) {
                                    let mut v = *n;
                                    for k in 0..4 {
                                        v.clip[k] = b.clip[k] + (n.clip[k] - b.clip[k]) * t;
                                    }
                                    verts.push(v);
                                }
                                let mut placed = std::mem::take(&mut self.replay_clip_placed);
                                let mut slots = std::mem::take(&mut self.replay_clip_slots);
                                let mut indices = std::mem::take(&mut self.replay_clip_indices);
                                super::clip_and_place_hardware(
                                    &verts,
                                    triangles,
                                    *viewport,
                                    *cull_mode,
                                    &mut placed,
                                    &mut slots,
                                    &mut indices,
                                );
                                self.replay_clip_verts = verts;
                                self.replay_clip_slots = slots;
                                if indices.is_empty() {
                                    self.replay_clip_placed = placed;
                                    self.replay_clip_indices = indices;
                                    continue;
                                }
                                let index_bytes = (indices.len() * 4) as u64;
                                let index_offset = self.stage(index_bytes, 4)?;
                                let staging = self.ring(index_offset, index_bytes);
                                // SAFETY: `staging` is sized for `index_bytes`.
                                unsafe {
                                    std::ptr::copy_nonoverlapping(
                                        indices.as_ptr() as *const u8,
                                        staging.as_mut_ptr(),
                                        index_bytes as usize,
                                    );
                                }
                                let vertex_bytes = (placed.len() * VERTEX_SIZE) as u64;
                                let vertex_offset = self.stage(vertex_bytes, 16)?;
                                let mut made = std::mem::take(&mut self.vertex_scratch);
                                Self::pack_placed_vertices(&placed, *size, *depth_map, *flip, &mut made);
                                let staging = self.ring(vertex_offset, vertex_bytes);
                                // SAFETY: `staging` is sized for `vertex_bytes`.
                                unsafe {
                                    std::ptr::copy_nonoverlapping(
                                        made.as_ptr() as *const u8,
                                        staging.as_mut_ptr(),
                                        vertex_bytes as usize,
                                    );
                                }
                                self.vertex_scratch = made;
                                draw_rec.placed = (vertex_offset, index_offset);
                                draw_rec.count = indices.len() as u32;
                                self.replay_clip_placed = placed;
                                self.replay_clip_indices = indices;
                                (self.ring.buffer, self.ring.buffer)
                            }
                            _ => (slot_buf, slot_buf),
                        }
                    } else {
                        (slot_buf, slot_buf)
                    };
                    self.record_with_buffers(&draw_rec, slot_buf, shading_buf, index_buf);
                }
                ReplayOp::DisplayTransfer { source, target, unscaled_constants, copy_size, output_tiled, try_blit, make_upright } => {
                    close_pass(self, &mut into);
                    let twin_blitted = *try_blit && self.blit_transfer(*source, *target, *unscaled_constants, *copy_size, *output_tiled, true);
                    if !twin_blitted {
                        let dst_scale = self.surfaces[*target].twin_scale;
                        let n = dst_scale as i32;
                        let mut c = *unscaled_constants;
                        c[0] *= n;
                        c[1] *= n;
                        c[2] *= n;
                        c[3] *= n;
                        c[9] *= n;
                        c[10] *= n;
                        let twin_size = (copy_size.0 * dst_scale, copy_size.1 * dst_scale);
                        self.dispatch_transfer((self.surface_view(*source, true), self.surface_view(*target, true)), c, twin_size)?;
                    }
                    self.surfaces[*target].twin_changed();
                    if *make_upright {
                        self.upright_image(*target, true)?;
                    }
                }
                ReplayOp::PostFx { color, depth, depth_map, reversed_depth, shadow } => {
                    close_pass(self, &mut into);
                    if let Err(error) = self.run_post_fx_explicit(*color, *depth, *depth_map, *reversed_depth, true, "replay", *shadow) {
                        log::error!("3D post-fx (replay) failed: {error}");
                    }
                }
            }
        }
        close_pass(self, &mut into);
        let replay_batch = self.batch;
        let probe = crate::stats::probe_start();
        self.submit()?;
        crate::stats::probe(crate::stats::P_RP_SUBMIT, probe);
        self.replay_slots[slot_idx].last_batch = Some(replay_batch);
        self.replay_batch = Some(replay_batch);
        Ok(true)
    }

    /// returns the upright screen image produced by the most recent `replay_between` call.
    pub(crate) fn replay_image(&mut self, screen: ScreenRef) -> Result<Option<crate::GpuScreen>, String> {
        if !self.direct {
            return Ok(None);
        }
        let Some(replay_batch) = self.replay_batch else {
            return Ok(None);
        };
        let replay_gen = self.replay_gen;
        let (row_pixels, rows) = screen.size;
        let found = self.surfaces.iter().position(|s| {
            s.addr == screen.addr && s.width == row_pixels && s.height == rows && s.kind == Kind::Color(screen.format) && !s.tiled
        });
        let Some(index) = found else { return Ok(None) };
        let Some(upright) = self.surfaces[index]
            .twin_upright
            .as_ref()
            .filter(|u| (replay_gen != 0 && u.replay_gen == replay_gen) || u.batch == replay_batch)
        else {
            return Ok(None);
        };
        let view = upright.image.view;
        let scale = self.surfaces[index].twin_scale;
        let (first, count) = screen.rows;
        let (width, height) = ((rows * scale) as f32, (row_pixels * scale) as f32);
        let (left, right) = ((first * scale) as f32, ((first + count) * scale) as f32);
        let (top, bottom) = (((row_pixels - screen.columns) * scale) as f32, (row_pixels * scale) as f32);
        Ok(Some(crate::GpuScreen {
            view,
            area: [left / width, top / height, (right - left) / width, (bottom - top) / height],
            bounds: [(left + 0.5) / width, (top + 0.5) / height, (right - 0.5) / width, (bottom - 0.5) / height],
        }))
    }

    #[cfg(test)]
    pub(crate) fn replay_pixels(&mut self, screen: ScreenRef) -> Result<(Vec<u8>, u32), String> {
        let replay_batch = self.replay_batch.ok_or("no replay frame rendered")?;
        let replay_gen = self.replay_gen;
        let (row_pixels, rows) = screen.size;
        let index = self
            .surfaces
            .iter()
            .position(|s| s.addr == screen.addr && s.width == row_pixels && s.height == rows && s.kind == Kind::Color(screen.format) && !s.tiled)
            .ok_or("no surface for replay screen")?;
        let upright = self.surfaces[index]
            .twin_upright
            .as_ref()
            .filter(|u| (replay_gen != 0 && u.replay_gen == replay_gen) || u.batch == replay_batch)
            .ok_or("replay screen has no upright image for replay batch")?;
        let image = upright.image.image;
        let s_scale = self.surfaces[index].twin_scale;
        let (width, height) = (rows * s_scale, row_pixels * s_scale);
        let size = (width * height * 4) as u64;
        self.begin()?;
        self.end_rendering();
        self.barrier();
        let buffer = self.buffer(size, vk::BufferUsageFlags::TRANSFER_DST, true)?;
        let region = [vk::BufferImageCopy::default()
            .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1))
            .image_extent(vk::Extent3D { width, height, depth: 1 })];
        // SAFETY: recording, outside rendering, image in general layout
        unsafe {
            self.device.cmd_copy_image_to_buffer(self.commands, image, vk::ImageLayout::GENERAL, buffer.buffer, &region);
        }
        self.submit()?;
        self.wait()?;
        let mut pixels = vec![0u8; size as usize];
        // SAFETY: GPU waited to idle, buffer is host-visible and mapped
        unsafe {
            if buffer.mapped.is_null() {
                self.device.destroy_buffer(buffer.buffer, None);
                self.device.free_memory(buffer.memory, None);
                return Err("replay readback buffer not mapped".into());
            }
            std::ptr::copy_nonoverlapping(buffer.mapped as *const u8, pixels.as_mut_ptr(), size as usize);
            self.device.destroy_buffer(buffer.buffer, None);
            self.device.free_memory(buffer.memory, None);
        }
        Ok((pixels, width))
    }

    /// the newest picture a display transfer left in a buffer for a screen,
    /// while guest memory still holds what the transfer wrote there, or the
    /// GPU has not written it back yet. from now on each picture it gets is
    /// kept as its batch finishes.
    pub(crate) fn screen(&mut self, addr: u32, (width, height): (u32, u32), stride: u32, format: ColorFormat, guest: &[u8]) -> Option<ScreenRef> {
        // the buffer the screen is rows of, maybe some rows into it
        let row_bytes = stride * Kind::Color(format).bytes();
        let found = self.surfaces.iter().position(|s| {
            s.kind == Kind::Color(format)
                && !s.tiled
                && s.width == stride
                && stride >= width
                && addr >= s.addr
                && (addr - s.addr).is_multiple_of(row_bytes)
                && (addr - s.addr) / row_bytes + height <= s.height
        })?;
        let s = &mut self.surfaces[found];
        let first = (addr - s.addr) / row_bytes;
        let shown = (first * row_bytes) as usize..((first + height) * row_bytes) as usize;
        if s.dirty.is_none() && !s.shadows(shown, guest) {
            return None;
        }
        let (surface, size) = (s.addr, (s.width, s.height));
        let batch = match &mut s.upright {
            Some(upright) => upright.current.then_some(upright.batch)?,
            None => {
                let screen = s.screen.as_mut().filter(|screen| screen.current)?;
                screen.watched = true;
                screen.batch
            }
        };
        Some(ScreenRef { addr: surface, size, format, batch, rows: (first, height), columns: width })
    }

    /// a screen's picture upright, RGBA the way the screen shows it, and the
    /// scale it is at, waiting for the GPU to finish it when it has not yet.
    /// none once a later picture took its buffer.
    pub(crate) fn picture(&mut self, screen: ScreenRef) -> Result<Option<Picture>, String> {
        // a presenter sharing the device has the pictures, the host none
        if self.direct {
            return Ok(None);
        }
        let (width, height) = screen.size;
        let find = |surfaces: &[Surface]| {
            surfaces.iter().position(|s| {
                s.addr == screen.addr && s.width == width && s.height == height && s.kind == Kind::Color(screen.format) && !s.tiled
            })
        };
        let picture = |surfaces: &[Surface], index: usize| {
            let capture = surfaces[index].screen.as_ref()?;
            capture.pictures.iter().find(|(batch, _)| *batch == screen.batch).map(|(_, image)| image.clone())
        };
        let Some(index) = find(&self.surfaces) else { return Ok(None) };
        let scale = self.surfaces[index].scale;
        let crop = |image: Arc<Vec<u8>>| Some((crop(image, screen, scale), scale));
        if let Some(image) = picture(&self.surfaces, index) {
            return Ok(crop(image));
        }
        // the buffer holds it until a later picture is drawn over it
        if self.surfaces[index].screen.as_ref().is_none_or(|capture| capture.batch != screen.batch) {
            return Ok(None);
        }
        self.wait_for(screen.batch)?;
        if let Some(image) = picture(&self.surfaces, index) {
            return Ok(crop(image));
        }
        // its batch finished before a screen showed the surface
        self.read_picture(index)?;
        Ok(picture(&self.surfaces, index).and_then(crop))
    }

    /// reads the picture a finished batch left in a surface's screen buffer.
    fn read_picture(&mut self, index: usize) -> Result<(), String> {
        let opaque = matches!(self.surfaces[index].kind, Kind::Color(ColorFormat::Rgb8 | ColorFormat::Rgb565));
        let Some(capture) = self.surfaces[index].screen.as_mut() else { return Ok(()) };
        let buffer = &capture.buffer;
        if buffer.incoherent {
            let range = [vk::MappedMemoryRange::default().memory(buffer.memory).offset(0).size(vk::WHOLE_SIZE)];
            // SAFETY: the memory is mapped and the GPU is done with it
            unsafe { self.device.invalidate_mapped_memory_ranges(&range) }.map_err(vk_error("invalidate memory"))?;
        }
        // SAFETY: the batch that filled the buffer is done, and nothing
        // writes it again before this returns
        let data = unsafe { std::slice::from_raw_parts(buffer.mapped, buffer.size as usize) };
        let mut pixels = data.to_vec();
        if opaque {
            for px in pixels.chunks_exact_mut(4) {
                px[3] = 0xFF;
            }
        }
        capture.pictures.push_back((capture.batch, Arc::new(pixels)));
        while capture.pictures.len() > 2 {
            capture.pictures.pop_front();
        }
        Ok(())
    }

    /// the pipeline display transfers run on, made the first time.
    fn transfer_pipeline(&mut self) -> Result<(vk::PipelineLayout, vk::DescriptorSetLayout, vk::Pipeline), String> {
        if self.transfer.is_none() {
            let images = [vk::DescriptorType::STORAGE_IMAGE; 2];
            self.transfer = Some(self.compute(TRANSFER_SPIRV, &images, 11 * 4)?);
        }
        let transfer = self.transfer.as_ref().expect("made above");
        Ok((transfer.layout, transfer.set_layout, transfer.pipeline))
    }

    /// the pipeline screens are turned upright into an image with, for a
    /// presenter sharing the device, made the first time.
    fn upright_image_pipeline(&mut self) -> Result<(vk::PipelineLayout, vk::DescriptorSetLayout, vk::Pipeline), String> {
        if self.upright_image.is_none() {
            let bindings = [vk::DescriptorType::STORAGE_IMAGE; 2];
            self.upright_image = Some(self.compute(UPRIGHT_IMAGE_SPIRV, &bindings, 2 * 4)?);
        }
        let upright = self.upright_image.as_ref().expect("made above");
        Ok((upright.layout, upright.set_layout, upright.pipeline))
    }

    /// the pipeline scaled screens are turned upright with, made the first
    /// time.
    fn upright_pipeline(&mut self) -> Result<(vk::PipelineLayout, vk::DescriptorSetLayout, vk::Pipeline), String> {
        if self.upright.is_none() {
            let bindings = [vk::DescriptorType::STORAGE_IMAGE, vk::DescriptorType::STORAGE_BUFFER];
            self.upright = Some(self.compute(UPRIGHT_SPIRV, &bindings, 2 * 4)?);
        }
        let upright = self.upright.as_ref().expect("made above");
        Ok((upright.layout, upright.set_layout, upright.pipeline))
    }

    /// the pipeline textures are read out of depth buffers with, made the
    /// first time.
    fn depth_pipeline(&mut self) -> Result<(vk::PipelineLayout, vk::DescriptorSetLayout, vk::Pipeline), String> {
        if self.depth.is_none() {
            let bindings = [vk::DescriptorType::STORAGE_BUFFER, vk::DescriptorType::STORAGE_BUFFER, vk::DescriptorType::STORAGE_IMAGE];
            self.depth = Some(self.compute(DEPTH_SPIRV, &bindings, 7 * 4)?);
        }
        let depth = self.depth.as_ref().expect("made above");
        Ok((depth.layout, depth.set_layout, depth.pipeline))
    }

    /// Compute pipeline that downscales a supersampled depth+stencil surface directly
    /// into a 1x readback buffer on GPUs without depth `BLIT_DST` support.
    fn depth_downscale_pipeline(&mut self) -> Result<(vk::PipelineLayout, vk::DescriptorSetLayout, vk::Pipeline), String> {
        if self.depth_downscale.is_none() {
            let bindings = [
                vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
                vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
                vk::DescriptorType::STORAGE_BUFFER,
            ];
            self.depth_downscale = Some(self.compute(DEPTH_DOWNSCALE_SPIRV, &bindings, 6 * 4)?);
        }
        let compute = self.depth_downscale.as_ref().expect("made above");
        Ok((compute.layout, compute.set_layout, compute.pipeline))
    }

    /// a compute pipeline running spirv, with a pushed descriptor per
    /// binding and push constants of push bytes.
    fn compute(&self, spirv: &[u8], bindings: &[vk::DescriptorType], push: u32) -> Result<Compute, String> {
        // SAFETY: plain object creation on our device, with create infos
        // that live as long as each call
        unsafe {
            let words = ash::util::read_spv(&mut Cursor::new(spirv)).map_err(|e| e.to_string())?;
            let shader = self
                .device
                .create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None)
                .map_err(vk_error("create a shader module"))?;
            let bindings: Vec<_> = bindings
                .iter()
                .enumerate()
                .map(|(binding, &kind)| {
                    vk::DescriptorSetLayoutBinding::default()
                        .binding(binding as u32)
                        .descriptor_type(kind)
                        .descriptor_count(1)
                        .stage_flags(vk::ShaderStageFlags::COMPUTE)
                })
                .collect();
            let set_layout_flags = if self.push.is_push() {
                vk::DescriptorSetLayoutCreateFlags::PUSH_DESCRIPTOR_KHR
            } else {
                vk::DescriptorSetLayoutCreateFlags::empty()
            };
            let set_layout = self
                .device
                .create_descriptor_set_layout(
                    &vk::DescriptorSetLayoutCreateInfo::default()
                        .flags(set_layout_flags)
                        .bindings(&bindings),
                    None,
                )
                .map_err(vk_error("create a descriptor set layout"))?;
            let set_layouts = [set_layout];
            let ranges = [vk::PushConstantRange::default().stage_flags(vk::ShaderStageFlags::COMPUTE).size(push)];
            let layout = self
                .device
                .create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default().set_layouts(&set_layouts).push_constant_ranges(&ranges),
                    None,
                )
                .map_err(vk_error("create a pipeline layout"))?;
            let stage = vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::COMPUTE)
                .module(shader)
                .name(c"main");
            let info = vk::ComputePipelineCreateInfo::default().stage(stage).layout(layout);
            let pipeline = self
                .device
                .create_compute_pipelines(self.pipeline_cache, &[info], None)
                .map_err(|(_, error)| format!("could not create a pipeline, {error}"))?[0];
            Ok(Compute { shader, set_layout, layout, pipeline })
        }
    }

    /// a buffer in the GPU's own memory of at least size bytes for depth
    /// samples on their way to a texture, grown when it has to be.
    fn samples(&mut self, size: u64) -> Result<vk::Buffer, String> {
        if let Some(samples) = self.samples.as_ref().filter(|samples| samples.size >= size) {
            return Ok(samples.buffer);
        }
        // the batch before may still use the old one
        self.submit()?;
        self.wait()?;
        self.begin()?;
        if let Some(old) = self.samples.take() {
            // SAFETY: the GPU is done with everything that used it
            unsafe {
                self.device.destroy_buffer(old.buffer, None);
                self.device.free_memory(old.memory, None);
            }
        }
        let size = size.next_power_of_two();
        // SAFETY: plain object creation on our device
        unsafe {
            let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST;
            let buffer = self
                .device
                .create_buffer(&vk::BufferCreateInfo::default().size(size).usage(usage).sharing_mode(vk::SharingMode::EXCLUSIVE), None)
                .map_err(vk_error("create a buffer"))?;
            let requirements = self.device.get_buffer_memory_requirements(buffer);
            let (memory, _) = self.allocate(requirements, vk::MemoryPropertyFlags::DEVICE_LOCAL)?;
            self.device.bind_buffer_memory(buffer, memory, 0).map_err(vk_error("bind buffer memory"))?;
            self.samples = Some(Local { buffer, memory, size });
            Ok(buffer)
        }
    }

    /// hands the batch being recorded to the GPU without waiting for it.
    /// recording goes on in another command buffer, once the GPU is done
    /// with the batch that used it last.
    fn submit(&mut self) -> Result<(), String> {
        if !self.recording {
            return Ok(());
        }
        self.end_rendering();
        if !self.replaying {
            self.flush_shadow_map_before_submit();
        }
        if self.replay_mode && !self.replaying && self.replay_slots[self.replay_build].batch_dirty {
            self.replay_flush_ring_copy()?;
        }
        self.mark(Work::Other, true);
        if let Some(&pool) = self.timing.as_ref().and_then(|timing| timing.statistics.as_ref()?.get(&self.commands)) {
            // SAFETY: begun when the batch began, outside rendering
            unsafe { self.device.cmd_end_query(self.commands, pool, 0) };
        }
        self.retire_finished()?;
        if self.free.is_empty() {
            self.block(Wait::Room)?;
        }
        // SAFETY: the command buffer is recording and gets submitted once
        unsafe {
            self.device.end_command_buffer(self.commands).map_err(vk_error("end a command buffer"))?;
            let buffers = [self.commands];
            let submit = [vk::SubmitInfo::default().command_buffers(&buffers)];
            let started = std::time::Instant::now();
            let _queue = self.queue_lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            crate::stats::QUEUE_WAIT_NS.fetch_add(started.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
            self.device.queue_submit(self.queue, &submit, self.fence).map_err(vk_error("submit"))?;
            let took = started.elapsed().as_secs_f64() * 1000.0;
            if took >= 20.0 {
                log::warn!(target: "zakuro_gpu::waits", "submitting a batch took {took:.0} ms");
            }
        }
        self.recording = false;
        self.reset_command_state();
        let next = self.free.pop().expect("a frame was freed above");
        let submitted = Frame {
            commands: std::mem::replace(&mut self.commands, next.commands),
            fence: std::mem::replace(&mut self.fence, next.fence),
            ring: std::mem::replace(&mut self.ring, next.ring),
            pending: Some(self.batch),
            descriptor_pools: self.push.take_current(),
        };
        self.in_flight.push_back(submitted);
        #[cfg(not(target_os = "horizon"))]
        for surface in &mut self.surfaces {
            surface.checked = false;
        }
        self.used = 0;
        if self.ring.size < self.ring_target_size {
            if let Ok(grown) = self.buffer(self.ring_target_size, ring_usage(), false) {
                let old = std::mem::replace(&mut self.ring, grown);
                self.destroy_buffer(&old);
            }
        }
        self.tables = None;
        self.programs.clear();
        self.uniforms.at = None;
        self.shading.at = None;
        self.post_fx.clear_shadow_casters();
        self.batch += 1;

        // textures nobody drew with for a while go, long after the GPU
        // last used them. Never evict while replaying or while any active/building
        // replay tape still holds a `vk::ImageView`/`vk::Image` handle to them.
        let batch = self.batch;
        if batch % 64 == 0 && !self.replaying {
            let mut pinned_views = Vec::new();
            let mut pinned_images = Vec::new();
            let mut pinned_copy_keys = Vec::new();
            for slot in &self.replay_slots {
                for op in &slot.ops {
                    match op {
                        ReplayOp::Draw { recorded, .. } => {
                            for view in recorded.views.into_iter().chain(recorded.pbr_views) {
                                if view != vk::ImageView::null() {
                                    pinned_views.push(view);
                                }
                            }
                        }
                        ReplayOp::CopyTexture { copy_key, memory_image, .. } => {
                            pinned_copy_keys.push(*copy_key);
                            if let Some(img) = *memory_image {
                                pinned_images.push(img);
                            }
                        }
                        _ => {}
                    }
                }
            }
            pinned_views.sort_unstable();
            pinned_views.dedup();
            pinned_images.sort_unstable();
            pinned_images.dedup();
            let stale: Vec<usize> = self
                .textures
                .iter()
                .filter(|(_, t)| {
                    batch - t.used > 600
                        && pinned_views.binary_search(&t.image.view).is_err()
                        && pinned_images.binary_search(&t.image.image).is_err()
                })
                .map(|(&k, _)| k)
                .collect();
            for key in stale {
                if let Some(texture) = self.textures.remove(&key) {
                    self.destroy_image(&texture.image);
                }
            }
            for twin in [false, true] {
                let stale: Vec<(DrawnTexture, u32)> = self
                    .copies(twin)
                    .iter()
                    .filter(|(k, c)| {
                        batch - c.used > 600
                            && pinned_views.binary_search(&c.image.view).is_err()
                            && !pinned_copy_keys.contains(k)
                    })
                    .map(|(&k, _)| k)
                    .collect();
                for key in stale {
                    if let Some(copy) = self.copies(twin).remove(&key) {
                        self.destroy_image(&copy.image);
                    }
                }
            }
        }
        self.replacing = (std::time::Duration::ZERO, 0);
        if !self.replaying {
            self.let_go_of_pictures();
        }
        Ok(())
    }

    /// Returns `true` when every GPU command buffer from `batch` is guaranteed
    /// to have finished executing (strictly before the oldest in-flight batch,
    /// or all prior batches when nothing is in flight). Never returns `true`
    /// for the currently recording batch (`batch >= self.batch`).
    fn batch_completed(&self, batch: u64) -> bool {
        if batch >= self.batch {
            return false;
        }
        match self.in_flight.front().and_then(|frame| frame.pending) {
            Some(oldest_in_flight) => batch < oldest_in_flight,
            None => true,
        }
    }

    /// Collects all `vk::ImageView` handles currently referenced by deferred
    /// twin draws or cached replay frame tapes so eviction never destroys a
    /// view that a future replay will bind.
    fn pinned_replaced_views(&self) -> HashSet<vk::ImageView> {
        let mut pinned = HashSet::new();
        for draw in &self.twin_draws {
            for view in draw.views.into_iter().chain(draw.pbr_views) {
                if self.replaced_by_view.contains_key(&view) {
                    pinned.insert(view);
                }
            }
        }
        for slot in &self.replay_slots {
            for op in &slot.ops {
                if let ReplayOp::Draw { recorded, .. } = op {
                    for view in recorded.views.into_iter().chain(recorded.pbr_views) {
                        if self.replaced_by_view.contains_key(&view) {
                            pinned.insert(view);
                        }
                    }
                }
            }
        }
        pinned
    }

    /// Retires an evicted `Replaced` entry safely: destroys the image/view and
    /// returns its slab range immediately if `replaced.used` has already
    /// completed on the GPU, otherwise queues it in `self.retired_replaced`
    /// until that batch finishes.
    fn retire_replaced(&mut self, replaced: Replaced) {
        self.replaced_by_view.remove(&replaced.image.view);
        self.replaced_bytes = self.replaced_bytes.saturating_sub(replaced.bytes);
        if self.batch_completed(replaced.used) {
            self.destroy_replaced_image(replaced.image);
        } else {
            self.retired_replaced.push((replaced.used, replaced.image));
        }
    }

    /// Destroys all deferred retired HD replacement images whose last-used GPU
    /// batch has completed, returning their slab ranges and freeing empty slabs.
    fn drain_retired_replaced(&mut self) {
        if self.retired_replaced.is_empty() {
            return;
        }
        let mut remaining = Vec::new();
        let mut ready = Vec::new();
        for (last_used, image) in std::mem::take(&mut self.retired_replaced) {
            if self.batch_completed(last_used) {
                ready.push(image);
            } else {
                remaining.push((last_used, image));
            }
        }
        self.retired_replaced = remaining;
        for image in ready {
            self.destroy_replaced_image(image);
        }
    }

    /// Returns the active effective VRAM budget for HD replacements, combining
    /// the static cap, live `VK_EXT_memory_budget` headroom, and any temporary
    /// OOM trim cap.
    fn effective_replaced_budget(&self) -> u64 {
        let mut budget = self.dynamic_replaced_budget.min(self.replaced_budget);
        if let Some(cap) = self.replaced_oom_cap {
            budget = budget.min(cap);
        }
        budget
    }

    /// Re-queries `VK_EXT_memory_budget` (when supported) and returns the
    /// updated effective HD replacement VRAM budget.
    fn refresh_replaced_budget(&mut self) -> u64 {
        self.dynamic_replaced_budget = query_vram_budget(
            &self._shared.instance,
            self._shared.physical,
            self.has_memory_budget,
            self.device_local_heap,
            self.replaced_slabs.backed_bytes(),
            self.replaced_budget,
        );
        self.effective_replaced_budget()
    }

    /// Evicts oldest off-screen `Replaced` textures (`used < self.batch` and
    /// not pinned by twin/replay draws) until `self.replaced_bytes <= target`
    /// or no evictable textures remain. Returns the number of bytes evicted.
    fn evict_replaced_to_budget(&mut self, target: u64) -> u64 {
        if self.replaced_bytes <= target {
            return 0;
        }
        let batch = self.batch;
        let pinned = self.pinned_replaced_views();
        let mut candidates: Vec<(u64, u64)> = self
            .replaced
            .iter()
            .filter(|(_, replaced)| replaced.used < batch && !pinned.contains(&replaced.image.view))
            .map(|(&hash, replaced)| (replaced.used, hash))
            .collect();
        candidates.sort_unstable();
        let mut evicted = 0u64;
        for (_, hash) in candidates {
            if self.replaced_bytes <= target {
                break;
            }
            if let Some(replaced) = self.replaced.remove(&hash) {
                evicted += replaced.bytes;
                self.retire_replaced(replaced);
            }
        }
        evicted
    }

    /// Recovers from a GPU OOM (`upload_picture` error) by immediately evicting
    /// oldest off-screen textures (at least 25% of `replaced_bytes` or `bytes * 2`),
    /// flushing in-flight deferred retirements so empty slabs are returned to
    /// Vulkan right away, dropping idle large staging buffers, and temporarily
    /// trimming the effective budget ceiling down toward live usage.
    fn recover_from_picture_oom(&mut self, failed_bytes: u64) {
        let _ = self.retire_finished();
        self.drain_retired_replaced();

        let evict_goal = (self.replaced_bytes / 4).max(failed_bytes.saturating_mul(2));
        let target = self.replaced_bytes.saturating_sub(evict_goal);
        let evicted = self.evict_replaced_to_budget(target);

        // If evicted images are still waiting on an earlier in-flight batch,
        // wait for in-flight batches so their slab memory is actually returned
        // to Vulkan immediately (note: does not disturb the recording batch).
        if !self.retired_replaced.is_empty() && !self.in_flight.is_empty() {
            let _ = self.wait();
            self.drain_retired_replaced();
        }

        // Release any completed reusable large staging buffers.
        let mut still_busy = Vec::new();
        for (last_used, buf) in std::mem::take(&mut self.picture_staging) {
            if self.batch_completed(last_used) {
                self.destroy_buffer(&buf);
            } else {
                still_busy.push((last_used, buf));
            }
        }
        self.picture_staging = still_busy;

        // Trim budget toward current live usage with a safe floor.
        let floor = (512 << 20)
            .min(self.local_vram / 4)
            .min(self.replaced_budget)
            .max(failed_bytes.min(self.replaced_budget));
        let trimmed = self.replaced_bytes.max(floor).min(self.replaced_budget);
        self.replaced_oom_cap = Some(match self.replaced_oom_cap {
            Some(prev) => prev.min(trimmed),
            None => trimmed,
        });
        self.replaced_last_oom_batch = self.batch;
        self.refresh_replaced_budget();

        // Resume quickly when eviction freed real VRAM; back off longer only if
        // nothing off-screen could be evicted.
        self.replacing_from = if evicted > 0 {
            self.batch + 2
        } else {
            self.batch + REPLACING_PAUSE
        };
        log::info!(
            "HD texture OOM recovery: evicted {} MiB, live={} MiB, slabs={}, effective_budget={} MiB",
            evicted >> 20,
            self.replaced_bytes >> 20,
            self.replaced_slabs.vk_allocation_count(),
            self.effective_replaced_budget() >> 20,
        );
    }

    /// Drops all uploaded replacement texture pack images and pending pack
    /// material reads, waiting for in-flight GPU work first so no command
    /// buffer or cached replay draw can reference a destroyed image.
    pub(crate) fn clear_replaced(&mut self) {
        for (_, (material, _)) in self.waiting.drain() {
            material.release();
        }
        self.replacing_from = 0;
        self.replaced_oom_cap = None;
        if self.replaced.is_empty()
            && self.retired_replaced.is_empty()
            && self.picture_staging.is_empty()
            && self.replaced_slabs.vk_allocation_count() == 0
        {
            self.replaced_bytes = 0;
            return;
        }
        let _ = self.submit();
        let _ = self.wait();
        let _queue = self.queue_lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        // SAFETY: queue_lock is held, so neither thread is submitting to the queue.
        let idle = unsafe { self.device.device_wait_idle() };
        drop(_queue);
        if let Err(error) = idle {
            log::warn!("clear_replaced: device_wait_idle failed ({error}), skipping image destruction");
            return;
        }
        self.twin_draws.clear();
        self.twinned_inputs = None;
        self.pending_delta = None;
        self.replay_active = None;
        self.replay_batch = None;
        for slot in &mut self.replay_slots {
            slot.reset_recording();
            slot.last_batch = None;
        }
        for (_, replaced) in std::mem::take(&mut self.replaced) {
            self.destroy_replaced_image(replaced.image);
        }
        for (_, image) in std::mem::take(&mut self.retired_replaced) {
            self.destroy_replaced_image(image);
        }
        for (_, buf) in std::mem::take(&mut self.picture_staging) {
            self.destroy_buffer(&buf);
        }
        self.replaced_by_view.clear();
        let device = &self.device;
        self.replaced_slabs.destroy_all(|memory| {
            // SAFETY: device is idle and all replacement images were destroyed above.
            unsafe { device.free_memory(memory, None) };
        });
        self.replaced_bytes = 0;
        self.refresh_replaced_budget();
    }

    /// pictures read for textures no longer drawn go rather than wait in
    /// memory to be uploaded. completed deferred retirements and idle staging
    /// buffers are reclaimed every batch; when live cache usage exceeds 7/8 of
    /// the effective VRAM budget, textures unused for `REPLACED_IDLE` batches
    /// are proactively trimmed down to 3/4.
    fn let_go_of_pictures(&mut self) {
        let batch = self.batch;
        self.waiting.retain(|_, (material, asked)| {
            let wanted = batch - *asked <= WAITING_IDLE;
            if !wanted {
                material.release();
            }
            wanted
        });
        self.drain_retired_replaced();

        // Free reusable large staging buffers once idle for REPLACED_IDLE batches.
        if !self.picture_staging.is_empty() {
            let mut kept = Vec::with_capacity(self.picture_staging.len());
            for (last_used, buf) in std::mem::take(&mut self.picture_staging) {
                if self.batch_completed(last_used) && batch.saturating_sub(last_used) > REPLACED_IDLE {
                    self.destroy_buffer(&buf);
                } else {
                    kept.push((last_used, buf));
                }
            }
            self.picture_staging = kept;
        }

        // Gradually relax a temporary OOM budget cap once streaming has been healthy.
        if let Some(cap) = self.replaced_oom_cap {
            if batch.saturating_sub(self.replaced_last_oom_batch) >= OOM_RECOVER_INTERVAL {
                let raised = cap.saturating_add(OOM_RECOVER_STEP);
                self.replaced_oom_cap = (raised < self.replaced_budget).then_some(raised);
                self.replaced_last_oom_batch = batch;
            }
        }

        // Never evict cached HD textures during `replay_between()` — `replay_between`
        // temporarily `mem::take`s `replay_slots[slot_idx].ops` across mid-replay
        // `submit()` calls, so evicting here could destroy a view the rest of the
        // replay tape is about to bind.
        if self.replaying {
            return;
        }
        // Periodically refresh VK_EXT_memory_budget so external OS VRAM pressure
        // (e.g. Chrome/Discord/OBS) is reflected proactively.
        let effective_budget = if batch % 8 == 0 {
            self.refresh_replaced_budget()
        } else {
            self.effective_replaced_budget()
        };

        if self.replaced_bytes <= effective_budget / 8 * 7 {
            return;
        }
        let pinned = self.pinned_replaced_views();
        let mut idle: Vec<(u64, u64)> = self
            .replaced
            .iter()
            .filter(|(_, replaced)| {
                batch.saturating_sub(replaced.used) > REPLACED_IDLE && !pinned.contains(&replaced.image.view)
            })
            .map(|(&hash, replaced)| (replaced.used, hash))
            .collect();
        idle.sort_unstable();
        let target = effective_budget / 4 * 3;
        for (_, hash) in idle {
            if self.replaced_bytes <= target {
                break;
            }
            if let Some(replaced) = self.replaced.remove(&hash) {
                self.retire_replaced(replaced);
            }
        }
    }

    /// waits for the GPU to finish everything handed to it.
    fn wait(&mut self) -> Result<(), String> {
        while !self.in_flight.is_empty() {
            self.block(Wait::Done)?;
        }
        Ok(())
    }

    /// waits for a batch, handing it to the GPU first if it is the one
    /// being recorded.
    fn wait_for(&mut self, batch: u64) -> Result<(), String> {
        if batch == self.batch {
            self.submit()?;
        }
        while self.in_flight.front().is_some_and(|frame| frame.pending.is_some_and(|pending| pending <= batch)) {
            self.block(Wait::Done)?;
        }
        Ok(())
    }

    /// retires the oldest batch in flight, timing the wait for it when the
    /// GPU's times are being measured.
    fn block(&mut self, why: Wait) -> Result<(), String> {
        let start = self.timing.is_some().then(std::time::Instant::now);
        let started = std::time::Instant::now();
        let _timer = crate::stats::time(&crate::stats::WAITING);
        self.retire_oldest()?;
        // a long wait is the GPU behind, a frame the player feels
        let took = started.elapsed().as_secs_f64() * 1000.0;
        if took >= 20.0 {
            log::warn!(target: "zakuro_gpu::waits", "waited {took:.0} ms for the GPU, {}", match why {
                Wait::Room => "for a batch to record in",
                Wait::Done => "for work to finish",
            });
        }
        if let (Some(start), Some(timing)) = (start, self.timing.as_mut()) {
            let waited = &mut timing.waited[why as usize];
            waited.0 += start.elapsed().as_secs_f64() * 1e3;
            waited.1 += 1;
        }
        Ok(())
    }

    /// frees the batches the GPU already finished, oldest first.
    fn retire_finished(&mut self) -> Result<(), String> {
        while let Some(frame) = self.in_flight.front() {
            // SAFETY: a fence of ours, submitted with its batch
            let done = unsafe { self.device.get_fence_status(frame.fence) }.map_err(vk_error("ask the GPU"))?;
            if !done {
                break;
            }
            self.retire_oldest()?;
        }
        Ok(())
    }

    /// waits for the oldest batch in flight and frees what it used.
    fn retire_oldest(&mut self) -> Result<(), String> {
        let Some(mut frame) = self.in_flight.pop_front() else { return Ok(()) };
        // On Horizon, wait in 500 ms slices rather than u64::MAX so a stalled
        // NVK fence logs diagnostics and bails out after 10 s instead of
        // freezing the console permanently.
        #[cfg(target_os = "horizon")]
        {
            const SLICE_NS: u64 = 500_000_000;
            const MAX_SLICES: u32 = 20;
            let mut slices = 0u32;
            loop {
                match unsafe { self.device.wait_for_fences(&[frame.fence], true, SLICE_NS) } {
                    Ok(()) => break,
                    Err(vk::Result::TIMEOUT) => {
                        slices += 1;
                        if slices % 4 == 0 {
                            log::warn!(
                                "GPU batch fence still waiting after {:.1}s ({} other batches in flight)",
                                slices as f64 * 0.5,
                                self.in_flight.len()
                            );
                        }
                        if slices >= MAX_SLICES {
                            // Keep the still-active frame in_flight so its command buffer
                            // and staging buffers are not reset while the GPU may use them.
                            self.in_flight.push_front(frame);
                            return Err("GPU batch fence timed out after 10s".to_owned());
                        }
                    }
                    Err(error) => {
                        self.in_flight.push_front(frame);
                        return Err(vk_error("wait for the GPU")(error));
                    }
                }
            }
        }
        #[cfg(not(target_os = "horizon"))]
        // SAFETY: the fence belongs to the batch, and the command buffer is
        // reset only once the GPU is done with it
        if let Err(error) = unsafe { self.device.wait_for_fences(&[frame.fence], true, u64::MAX) } {
            self.in_flight.push_front(frame);
            return Err(vk_error("wait for the GPU")(error));
        }
        unsafe {
            self.device.reset_fences(&[frame.fence]).map_err(vk_error("reset a fence"))?;
            self.device
                .reset_command_buffer(frame.commands, vk::CommandBufferResetFlags::empty())
                .map_err(vk_error("reset a command buffer"))?;
        }
        let batch = frame.pending.take();
        self.push.return_spare(&self.device, &mut frame.descriptor_pools)?;
        self.add_times(frame.commands)?;
        self.free.push(frame);
        // the buffers pictures were uploaded from in it, and any evicted HD
        // replacement images waiting for this batch to complete.
        if let Some(batch) = batch {
            let (done, waiting) = std::mem::take(&mut self.staged).into_iter().partition(|&(staged, _)| staged <= batch);
            self.staged = waiting;
            for (_, buffer) in done {
                self.destroy_buffer(&buffer);
            }
        }
        self.drain_retired_replaced();
        // pictures for screens are read out before a later batch can draw
        // over them
        for index in 0..self.surfaces.len() {
            let finished = self.surfaces[index].screen.as_ref().is_some_and(|capture| capture.watched && Some(capture.batch) == batch);
            if finished {
                self.read_picture(index)?;
            }
        }
        Ok(())
    }

    /// writes the given surfaces back to guest memory, from their captures
    /// when those still hold them, else running the batch and reading them
    /// back.
    fn write_back<M: GpuMemory>(&mut self, memory: &mut M, dirty: Vec<usize>) -> Result<(), String> {
        if dirty.is_empty() {
            return Ok(());
        }
        let _timer = crate::stats::time(&crate::stats::WRITE_BACK);
        self.mark(Work::Download, false);
        let (captured, others): (Vec<usize>, Vec<usize>) =
            dirty.into_iter().partition(|&i| self.surfaces[i].captured().is_some());
        if !others.is_empty() {
            self.run(memory, others)?;
        }
        for i in captured {
            // running the others may have finished it already
            let Some(capture) = self.surfaces[i].captured() else { continue };
            let batch = capture.batch;
            self.wait_for(batch)?;
            let Some(capture) = self.surfaces[i].captured() else { continue };
            let buffer = &capture.buffer;
            if buffer.incoherent {
                let range = [vk::MappedMemoryRange::default().memory(buffer.memory).offset(0).size(vk::WHOLE_SIZE)];
                // SAFETY: the memory is mapped and the GPU is done with it
                unsafe { self.device.invalidate_mapped_memory_ranges(&range) }.map_err(vk_error("invalidate memory"))?;
            }
            // SAFETY: the batch that filled the buffer is done, and nothing
            // writes it again before this returns
            let data = unsafe { std::slice::from_raw_parts(buffer.mapped, buffer.size as usize) };
            self.store(memory, i, data);
        }
        Ok(())
    }

    /// runs what the batch recorded, then reads the given surfaces back and
    /// writes them to guest memory.
    fn run<M: GpuMemory>(&mut self, memory: &mut M, dirty: Vec<usize>) -> Result<(), String> {
        self.begin()?;
        self.end_rendering();

        // room for every surface to write back, colors as RGBA, depth as a
        // word and stencil as a byte per sample. on GPUs that can't blit depth
        // buffers, downscale directly into a 1x readback buffer via compute
        // shader when possible (25x less bandwidth at 5x), falling back to CPU
        // `scale_down_depth` only if width isn't 4-pixel aligned or views failed.
        let gpu_downscales_depth = |s: &Surface| {
            s.scale > 1
                && s.native.is_none()
                && matches!(s.kind, Kind::Depth(_))
                && s.image.depth_views.is_some()
                && s.width.is_multiple_of(4)
        };
        let factor = |s: &Surface| {
            if s.scale > 1 && s.native.is_none() && matches!(s.kind, Kind::Depth(_)) && !gpu_downscales_depth(s) {
                s.scale
            } else {
                1
            }
        };
        let size_of = |s: &Surface| {
            let pixels = (s.width * s.height * factor(s) * factor(s)) as u64;
            match s.kind {
                Kind::Color(_) => pixels * 4,
                Kind::Depth(_) => pixels * 5,
            }
        };
        let stride_of = |s: &Surface| (size_of(s) + 3) & !3;
        let total: u64 = dirty.iter().map(|&i| stride_of(&self.surfaces[i])).sum();
        if total > self.readback.as_ref().map_or(0, |b| b.size) {
            if let Some(old) = self.readback.take() {
                // SAFETY: the old buffer was last used by a batch already
                // waited for
                unsafe {
                    self.device.destroy_buffer(old.buffer, None);
                    self.device.free_memory(old.memory, None);
                }
            }
            self.readback = Some(self.buffer(
                total.next_power_of_two(),
                vk::BufferUsageFlags::TRANSFER_DST | vk::BufferUsageFlags::STORAGE_BUFFER,
                true,
            )?);
        }

        let mut offsets = Vec::with_capacity(dirty.len());
        self.barrier();
        let mut blitted = false;
        for &i in &dirty {
            if self.surfaces[i].scale > 1 && self.surfaces[i].native.is_some() {
                self.blit(i, false);
                blitted = true;
            }
        }
        if blitted {
            self.barrier();
        }
        let readback = self.readback.as_ref().map_or(vk::Buffer::null(), |b| b.buffer);
        let mut offset = 0u64;
        for &i in &dirty {
            let use_gpu_downscale = gpu_downscales_depth(&self.surfaces[i]);
            if use_gpu_downscale {
                let (width, height, scale, (depth_view, stencil_view)) = {
                    let s = &self.surfaces[i];
                    (s.width, s.height, s.scale, s.image.depth_views.expect("checked above"))
                };
                let (layout, set_layout, pipeline) = self.depth_downscale_pipeline()?;
                let depth_info = [vk::DescriptorImageInfo::default()
                    .sampler(self.default_sampler)
                    .image_view(depth_view)
                    .image_layout(vk::ImageLayout::GENERAL)];
                let stencil_info = [vk::DescriptorImageInfo::default()
                    .sampler(self.default_sampler)
                    .image_view(stencil_view)
                    .image_layout(vk::ImageLayout::GENERAL)];
                let out_info = [vk::DescriptorBufferInfo::default().buffer(readback).offset(0).range(vk::WHOLE_SIZE)];
                let writes = [
                    vk::WriteDescriptorSet::default()
                        .dst_binding(0)
                        .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                        .image_info(&depth_info),
                    vk::WriteDescriptorSet::default()
                        .dst_binding(1)
                        .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                        .image_info(&stencil_info),
                    vk::WriteDescriptorSet::default()
                        .dst_binding(2)
                        .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                        .buffer_info(&out_info),
                ];
                let pixels = width * height;
                let depth_word_offset = (offset / 4) as u32;
                let stencil_word_offset = depth_word_offset + pixels;
                let floats = (self.depth_format == FLOAT_DEPTH_FORMAT) as u32;
                let constants = [width, height, scale, floats, depth_word_offset, stencil_word_offset];
                let constants: Vec<u8> = constants.iter().flat_map(|c| c.to_le_bytes()).collect();
                // SAFETY: recording, outside rendering; views live for this batch and
                // `readback` is sized to hold all surfaces at their aligned offsets.
                unsafe {
                    self.last_draw_state = None;
                    self.pushed_descriptors = [None; GRAPHICS_BINDINGS];
                    self.device.cmd_bind_pipeline(self.commands, vk::PipelineBindPoint::COMPUTE, pipeline);
                    self.push.push_or_bind(&self.device, self.commands, vk::PipelineBindPoint::COMPUTE, layout, set_layout, &writes)?;
                    self.device.cmd_push_constants(self.commands, layout, vk::ShaderStageFlags::COMPUTE, 0, &constants);
                    self.unfenced = true;
                    self.device.cmd_dispatch(self.commands, width.div_ceil(8), height.div_ceil(8), 1);
                }
                offsets.push(offset);
                offset += stride_of(&self.surfaces[i]);
                continue;
            }
            let s = &self.surfaces[i];
            let n = factor(s);
            let extent = vk::Extent3D { width: s.width * n, height: s.height * n, depth: 1 };
            let region = |at: u64, aspect: vk::ImageAspectFlags| {
                vk::BufferImageCopy::default()
                    .buffer_offset(at)
                    .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(aspect).layer_count(1))
                    .image_extent(extent)
            };
            let pixels = (s.width * s.height * n * n) as u64;
            let regions: Vec<_> = match s.kind {
                Kind::Color(_) => vec![region(offset, vk::ImageAspectFlags::COLOR)],
                Kind::Depth(_) => vec![
                    region(offset, vk::ImageAspectFlags::DEPTH),
                    region(offset + pixels * 4, vk::ImageAspectFlags::STENCIL),
                ],
            };
            let image = s.native.as_ref().unwrap_or(&s.image).image;
            // SAFETY: recording, outside rendering, into a buffer big enough
            // for every region
            self.unfenced = true;
            unsafe { self.device.cmd_copy_image_to_buffer(self.commands, image, vk::ImageLayout::GENERAL, readback, &regions) };
            offsets.push(offset);
            offset += stride_of(s);
        }
        let to_host = [vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
            .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::HOST)
            .dst_access_mask(vk::AccessFlags2::HOST_READ)];
        // SAFETY: recording
        unsafe { self.cmd_pipeline_barrier2(&vk::DependencyInfo::default().memory_barriers(&to_host)) };

        self.submit()?;
        self.wait()?;
        let Some(readback) = self.readback.as_ref() else { return Ok(()) };
        if readback.incoherent {
            let range = [vk::MappedMemoryRange::default().memory(readback.memory).offset(0).size(vk::WHOLE_SIZE)];
            // SAFETY: the memory is mapped and the GPU is done with it
            unsafe { self.device.invalidate_mapped_memory_ranges(&range) }.map_err(vk_error("invalidate memory"))?;
        }
        let mapped = readback.mapped;
        for (&i, &offset) in dirty.iter().zip(&offsets) {
            // SAFETY: the GPU finished writing the buffer, and the range was
            // sized for this surface
            let data = unsafe { std::slice::from_raw_parts(mapped.add(offset as usize), size_of(&self.surfaces[i]) as usize) };
            match factor(&self.surfaces[i]) {
                1 => self.store(memory, i, data),
                n => {
                    let (width, height) = (self.surfaces[i].width, self.surfaces[i].height);
                    let data = scale_down_depth(data, width, height, n);
                    self.store(memory, i, &data);
                }
            }
        }
        Ok(())
    }

    /// writes what the GPU read back of a surface to guest memory.
    fn store<M: GpuMemory>(&mut self, memory: &mut M, index: usize, data: &[u8]) {
        // the drawing goes over some rows of a shadow a pixel stood in for
        self.surfaces[index].shadow();
        let s = &self.surfaces[index];
        let (width, height, kind, tiled) = (s.width, s.height, s.kind, s.tiled);
        let pixels = (width * height) as usize;
        // only the rows drawn, the others can be another buffer's by now
        let (first, last) = s.dirty.unwrap_or((0, height));
        let mut bytes = vec![0u8; pixels * kind.bytes() as usize];
        match kind {
            Kind::Color(format) => {
                let bpp = format.bytes_per_pixel();
                for y in first..last {
                    for x in 0..width {
                        let at = (((height - 1 - y) * width + x) * 4) as usize;
                        let rgba = [data[at], data[at + 1], data[at + 2], data[at + 3]];
                        let out = pixel_offset(tiled, x, y, width, bpp as u32);
                        format.encode(rgba, &mut bytes[out..out + bpp]);
                    }
                }
            }
            Kind::Depth(sample) => {
                let (depths, stencils) = data.split_at(pixels * 4);
                let floats = self.depth_format == FLOAT_DEPTH_FORMAT;
                for y in first..last {
                    for x in 0..width {
                        let i = ((height - 1 - y) * width + x) as usize;
                        let word = u32::from_le_bytes(depths[i * 4..i * 4 + 4].try_into().unwrap());
                        let d24 = if floats { d24_from_float(f32::from_bits(word)) } else { word & 0xFF_FFFF };
                        let out = morton_offset(x, y, width, sample) as usize;
                        match sample {
                            2 => {
                                let d16 = ((d24 as u64 * 0xFFFF + 0x7F_FFFF) / 0xFF_FFFF) as u16;
                                bytes[out..out + 2].copy_from_slice(&d16.to_le_bytes());
                            }
                            3 => bytes[out..out + 3].copy_from_slice(&d24.to_le_bytes()[..3]),
                            _ => {
                                let word = d24 | (stencils[i] as u32) << 24;
                                bytes[out..out + 4].copy_from_slice(&word.to_le_bytes());
                            }
                        }
                    }
                }
            }
        }
        let row = s.row_bytes() as usize;
        let addr = s.addr;
        let rows = first as usize * row..last as usize * row;
        let drawn = bytes[rows.clone()].to_vec();
        // what was written over the buffer since the image last matched it
        // came after the drawing and stays, the console's GPU had put its
        // pixels in memory first. the CPU's writes and the files services
        // read have them written back first, see guard_writes, this keeps
        // what anything else wrote, but for bytes it left as they were
        if s.shadow.len() == bytes.len() {
            let mut now = vec![0u8; rows.len()];
            memory.read(addr + rows.start as u32, &mut now);
            let was = &s.shadow[rows.clone()];
            // the title reused the memory, for its heap say (Chapter 15, or
            // LensFlareShader in How to Play where 99% of a 64 KiB struct is
            // zero-initialized and only 159 of 16,384 words differ from the
            // zero shadow): what it wrote is newer than anything drawn there,
            // all of it, also where it wrote what the bytes held before, a
            // zero over a black pixel, which compares as untouched and would
            // get the drawing's byte, a broken pointer or float in the title's data
            let words = now.len() / 4;
            let changed = now.chunks_exact(4).zip(was.chunks_exact(4)).filter(|(held, was)| held != was).count();
            // a handful of words in VRAM is the CPU writing beside the drawing,
            // those merge below; in FCRAM heap or a depth buffer (or >16 words
            // anywhere) the memory has been given to something else
            if words > 0
                && s.stale.is_none()
                && (changed > 16
                    || changed * 8 > words
                    || (changed > 0
                        && (matches!(s.kind, Kind::Depth(_))
                            || (0x1400_0000..0x1800_0000).contains(&addr))))
            {
                static LOGGED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                if LOGGED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 20 {
                    log::warn!(
                        target: "zakuro_gpu::diag",
                        "not writing back {addr:08x} {}x{} {:?}: memory changed under {changed} of its {words} drawn words, the title has it for something else",
                        s.width, s.height, s.kind
                    );
                }
                let surface = &mut self.surfaces[index];
                surface.untwin();
                surface.shadow.clear();
                surface.pixel = None;
                surface.dirty = None;
                surface.guarded = None;
                surface.write_guarded = None;
                surface.cleared = None;
                surface.stale = None;
                surface.checked = false;
                surface.replaced();
                self.replay_untwin(index);
                return;
            }
            if changed > 0 {
                static MERGED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                if MERGED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 40 {
                    log::warn!(
                        target: "zakuro_gpu::diag",
                        "merging write-back {addr:08x} {}x{} {:?}: {changed} of {words} words changed under it",
                        s.width, s.height, s.kind
                    );
                }
            }
            // what the CPU wrote it wrote in runs, a changed byte has the
            // bytes around it be the CPU's as well
            const RUN: usize = 16;
            for ((out, held), was) in bytes[rows.clone()].chunks_mut(RUN).zip(now.chunks(RUN)).zip(was.chunks(RUN)) {
                if held != was {
                    out.copy_from_slice(held);
                }
            }
        }
        // and the bytes a fill wrote over since are memory's whatever they hold
        if let Some((from, to)) = s.stale {
            let (from, to) = ((from as usize).max(rows.start), (to as usize).min(rows.end));
            if from < to {
                let mut now = vec![0u8; to - from];
                memory.read(addr + from as u32, &mut now);
                bytes[from..to].copy_from_slice(&now);
            }
        }
        memory.write(addr + rows.start as u32, &bytes[rows.clone()]);
        let surface = &mut self.surfaces[index];
        if surface.shadow.len() == bytes.len() {
            // the image still matches what memory held where it did before,
            // and the rows written hold what it drew, what memory kept
            // instead shows as a change the next time it is looked up
            surface.shadow[rows].copy_from_slice(&drawn);
        } else {
            // what memory holds now, the rows drawn and the others as they were
            memory.read(addr, &mut bytes);
            surface.shadow = bytes;
        }
        surface.dirty = None;
        surface.guarded = None;
        surface.write_guarded = None;
        surface.cleared = None;
        // where a fill wrote, the image is behind memory, which it takes
        // again before it is used, whatever the shadow came to hold
        if surface.stale.take().is_some() {
            surface.shadow.clear();
            surface.pixel = None;
            surface.checked = false;
        }
    }
}

/// the range of memory to guard for the rows drawn, which joins the rows
/// guarded before, none when they all were.
fn widen(guarded: &mut Option<(u32, u32)>, dirty: Option<(u32, u32)>, addr: u32, row: u32) -> Option<(u32, u32)> {
    let (start, end) = dirty?;
    if guarded.is_some_and(|(from, to)| from <= start && end <= to) {
        return None;
    }
    // all of it, which overlaps what was guarded before and joins it
    let (start, end) = guarded.map_or((start, end), |(from, to)| (from.min(start), to.max(end)));
    *guarded = Some((start, end));
    Some((addr + start * row, (end - start) * row))
}

/// a color format as the transfer shader numbers it, the register's value.
pub(crate) fn format_index(format: ColorFormat) -> i32 {
    match format {
        ColorFormat::Rgba8 => 0,
        ColorFormat::Rgb8 => 1,
        ColorFormat::Rgb565 => 2,
        ColorFormat::Rgb5A1 => 3,
        ColorFormat::Rgba4 => 4,
    }
}

impl Drop for Hardware {
    fn drop(&mut self) {
        // the compiler first, it uses the cache, the layout and the modules
        let (unclaimed, compiler_dirty) = self.compiler.finish(self.kept_pipelines.as_deref());
        let _queue = self.queue_lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        // SAFETY: queue_lock is held so no other thread submits while waiting for idle
        unsafe {
            let _ = self.device.device_wait_idle();
        }
        drop(_queue);
        // SAFETY: the GPU is idle before anything it uses goes
        unsafe {
            if self.pipeline_cache_dirty || compiler_dirty {
                if let Some(path) = &self.kept_pipelines {
                    save_pipeline_cache(&self.device, self.pipeline_cache, path);
                }
            }
            self.device.destroy_pipeline_cache(self.pipeline_cache, None);
            for texture in self.textures.values() {
                self.destroy_image(&texture.image);
            }
            for copy in self.copies.values().chain(self.twin_copies.values()) {
                self.destroy_image(&copy.image);
            }
            for (_, replaced) in std::mem::take(&mut self.replaced) {
                self.destroy_replaced_image(replaced.image);
            }
            for (_, image) in std::mem::take(&mut self.retired_replaced) {
                self.destroy_replaced_image(image);
            }
            self.replaced_by_view.clear();
            let device = &self.device;
            self.replaced_slabs.destroy_all(|memory| {
                device.free_memory(memory, None);
            });
            for (_, buffer) in std::mem::take(&mut self.picture_staging) {
                self.destroy_buffer(&buffer);
            }
            for (_, buffer) in &self.staged {
                self.destroy_buffer(buffer);
            }
            for surface in &self.surfaces {
                self.destroy_image(&surface.image);
                let uprights = [&surface.upright, &surface.twin_upright].into_iter().flatten().map(|upright| &upright.image);
                let inits = surface.twin_init.iter().flatten();
                for image in [&surface.native, &surface.twin].into_iter().flatten().chain(uprights).chain(inits) {
                    self.destroy_image(image);
                }
            }
            for slot in &self.replay_slots {
                if let Some(buf) = &slot.buffer {
                    self.device.destroy_buffer(buf.buffer, None);
                    self.device.free_memory(buf.memory, None);
                }
            }
            self.destroy_image(&self.blank);
            let captures = self.surfaces.iter().flat_map(|s| [&s.capture, &s.screen]).filter_map(|c| c.as_ref().map(|c| &c.buffer));
            let rings = self.free.iter().chain(&self.in_flight).map(|frame| &frame.ring);
            let buffers = [Some(&self.ring), self.readback.as_ref()].into_iter().flatten().chain(rings);
            for buffer in buffers.chain(captures) {
                self.device.destroy_buffer(buffer.buffer, None);
                self.device.free_memory(buffer.memory, None);
            }
            for compute in [&self.transfer, &self.depth, &self.depth_downscale, &self.upright, &self.upright_image].into_iter().flatten() {
                self.device.destroy_pipeline(compute.pipeline, None);
                self.device.destroy_pipeline_layout(compute.layout, None);
                self.device.destroy_descriptor_set_layout(compute.set_layout, None);
                self.device.destroy_shader_module(compute.shader, None);
            }
            self.destroy_post_fx();
            if let Some(samples) = &self.samples {
                self.device.destroy_buffer(samples.buffer, None);
                self.device.free_memory(samples.memory, None);
            }
            for &pipeline in self.pipelines.values().chain(&unclaimed) {
                self.device.destroy_pipeline(pipeline, None);
            }
            if let Some(libraries) = &self.libraries {
                libraries.destroy(&self.device);
            }
            for &sampler in self.samplers.values() {
                self.device.destroy_sampler(sampler, None);
            }
            self.device.destroy_shader_module(self.vertex_shader, None);
            self.device.destroy_shader_module(self.fragment_shader, None);
            self.device.destroy_shader_module(self.depth_fragment_shader, None);
            self.device.destroy_shader_module(self.shade_shader, None);
            if let Some([tcs, tes]) = self.tess_shaders {
                self.device.destroy_shader_module(tcs, None);
                self.device.destroy_shader_module(tes, None);
            }
            for &module in self.modules.values() {
                self.device.destroy_shader_module(module, None);
            }
            self.device.destroy_pipeline_layout(self.layout, None);
            self.device.destroy_descriptor_set_layout(self.set_layout, None);
            self.device.destroy_fence(self.fence, None);
            for frame in self.free.iter_mut().chain(&mut self.in_flight) {
                for pool in frame.descriptor_pools.drain(..) {
                    self.device.destroy_descriptor_pool(pool, None);
                }
                self.device.destroy_fence(frame.fence, None);
            }
            self.push.destroy(&self.device);
            self.device.destroy_command_pool(self.pool, None);
            // the device goes with the last of the presenter and this
        }
    }
}

// SAFETY: the mapped pointers belong to buffers only this value uses, and
// Vulkan handles may move between threads
unsafe impl Send for Hardware {}

/// the part of a buffer's upright picture a screen shows. a row of the
/// buffer is a column of the picture, and a row's first pixels are the
/// bottom of the screen, a longer row reaches past its top.
fn crop(image: Arc<Vec<u8>>, screen: ScreenRef, scale: u32) -> Arc<Vec<u8>> {
    let (row_pixels, rows) = screen.size;
    let (first, count) = screen.rows;
    if first == 0 && count == rows && screen.columns == row_pixels {
        return image;
    }
    let width = (rows * scale) as usize;
    let (left, right) = ((first * scale) as usize, ((first + count) * scale) as usize);
    let (top, bottom) = (((row_pixels - screen.columns) * scale) as usize, (row_pixels * scale) as usize);
    let mut out = Vec::with_capacity((right - left) * (bottom - top) * 4);
    for y in top..bottom {
        out.extend_from_slice(&image[(y * width + left) * 4..(y * width + right) * 4]);
    }
    Arc::new(out)
}

/// the Vulkan logic op for one of the PICA's.
fn logic_op(op: LogicOp) -> vk::LogicOp {
    match op {
        LogicOp::Clear => vk::LogicOp::CLEAR,
        LogicOp::And => vk::LogicOp::AND,
        LogicOp::AndReverse => vk::LogicOp::AND_REVERSE,
        LogicOp::Copy => vk::LogicOp::COPY,
        LogicOp::Set => vk::LogicOp::SET,
        LogicOp::CopyInverted => vk::LogicOp::COPY_INVERTED,
        LogicOp::Noop => vk::LogicOp::NO_OP,
        LogicOp::Invert => vk::LogicOp::INVERT,
        LogicOp::Nand => vk::LogicOp::NAND,
        LogicOp::Or => vk::LogicOp::OR,
        LogicOp::Nor => vk::LogicOp::NOR,
        LogicOp::Xor => vk::LogicOp::XOR,
        LogicOp::Equivalent => vk::LogicOp::EQUIVALENT,
        LogicOp::AndInverted => vk::LogicOp::AND_INVERTED,
        LogicOp::OrReverse => vk::LogicOp::OR_REVERSE,
        LogicOp::OrInverted => vk::LogicOp::OR_INVERTED,
    }
}

/// texels, rows of width, at n times their size each way, each the square
/// of them that a nearest blit up makes of it.
fn scale_up<T: Copy>(texels: &[T], width: u32, height: u32, n: u32) -> Vec<T> {
    let (width, height, n) = (width as usize, height as usize, n as usize);
    let mut scaled = Vec::with_capacity(texels.len() * n * n);
    for row in texels.chunks(width).take(height) {
        let start = scaled.len();
        scaled.extend(row.iter().flat_map(|&texel| std::iter::repeat_n(texel, n)));
        for _ in 1..n {
            scaled.extend_from_within(start..start + width * n);
        }
    }
    scaled
}

/// a depth buffer read back at n times its size, its words then its
/// stencil bytes, at its own size, each pixel the one a nearest blit down
/// takes, the one at the middle of the square it was scaled to. at an even
/// n the middle falls between two texels, where GPUs' blits pick either
/// one as their rounding goes, and this takes the one the spec's floor does.
fn scale_down_depth(data: &[u8], width: u32, height: u32, n: u32) -> Vec<u8> {
    let (width, height, n) = (width as usize, height as usize, n as usize);
    let scaled = width * n;
    let (words, stencil) = data.split_at(width * height * n * n * 4);
    let mut out = vec![0u8; width * height * 5];
    let (out_words, out_stencil) = out.split_at_mut(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let from = (y * n + n / 2) * scaled + x * n + n / 2;
            let to = y * width + x;
            out_words[to * 4..to * 4 + 4].copy_from_slice(&words[from * 4..from * 4 + 4]);
            out_stencil[to] = stencil[from];
        }
    }
    out
}

/// the float FLOAT_DEPTH_FORMAT holds a 24-bit depth as, the one nearest
/// what it stands for, which clearing a depth buffer to it gives in either
/// format. d24_from_float gives the 24 bits back.
fn float_depth(d24: u32) -> f32 {
    d24 as f32 / 16_777_215.0
}

/// the 24-bit depth nearest a float one, a half going up, as depth.comp
/// works it out too, and as DEPTH_FORMAT would hold what was drawn, give or
/// take how the GPU rounds halves.
fn d24_from_float(depth: f32) -> u32 {
    (depth as f64 * 16_777_215.0 + 0.5).floor().clamp(0.0, 16_777_215.0) as u32
}

fn has_extension(extensions: &[vk::ExtensionProperties], name: &std::ffi::CStr) -> bool {
    extensions.iter().any(|e| e.extension_name_as_c_str() == Ok(name))
}

/// whether the renderer can draw on a GPU: Vulkan 1.3 native OR Vulkan 1.1+ with
/// `VK_KHR_dynamic_rendering` + `VK_KHR_synchronization2` + `VK_EXT_extended_dynamic_state`
/// and a supported depth format. Hardware `depthClamp` and `VK_KHR_push_descriptor` are
/// preferred when present and fall back to portable shader clamping / rotating descriptor pools.
fn renders_on(instance: &ash::Instance, device: vk::PhysicalDevice) -> bool {
    // SAFETY: queries on a GPU of the instance
    let (properties, extensions) = unsafe {
        (
            instance.get_physical_device_properties(device),
            instance.enumerate_device_extension_properties(device).unwrap_or_default(),
        )
    };
    if depth_format(instance, device).is_none() {
        return false;
    }
    let force_compat = crate::device::force_vk11_fallback();
    if !force_compat && properties.api_version >= vk::API_VERSION_1_3 {
        let mut f13 = vk::PhysicalDeviceVulkan13Features::default();
        let mut features2 = vk::PhysicalDeviceFeatures2::default().push_next(&mut f13);
        // SAFETY: `device` belongs to `instance` and `f13` lives for the call.
        unsafe { instance.get_physical_device_features2(device, &mut features2) };
        if f13.dynamic_rendering == vk::TRUE && f13.synchronization2 == vk::TRUE {
            return true;
        }
    }
    if properties.api_version < vk::API_VERSION_1_1 {
        return false;
    }
    let has_dyn_ren = has_extension(&extensions, ash::khr::dynamic_rendering::NAME);
    let has_sync2 = has_extension(&extensions, ash::khr::synchronization2::NAME);
    let has_eds = has_extension(&extensions, ash::ext::extended_dynamic_state::NAME);
    if !(has_dyn_ren && has_sync2 && has_eds) {
        return false;
    }
    let mut dyn_ren_feat = vk::PhysicalDeviceDynamicRenderingFeatures::default();
    let mut sync2_feat = vk::PhysicalDeviceSynchronization2Features::default();
    let mut eds_feat = vk::PhysicalDeviceExtendedDynamicStateFeaturesEXT::default();
    let mut features2 = vk::PhysicalDeviceFeatures2::default()
        .push_next(&mut dyn_ren_feat)
        .push_next(&mut sync2_feat)
        .push_next(&mut eds_feat);
    // SAFETY: `device` belongs to `instance` and feature structs live for the call.
    unsafe { instance.get_physical_device_features2(device, &mut features2) };
    dyn_ren_feat.dynamic_rendering == vk::TRUE
        && sync2_feat.synchronization2 == vk::TRUE
        && eds_feat.extended_dynamic_state == vk::TRUE
}

/// the format a GPU draws depth buffers into, DEPTH_FORMAT, the console's
/// 24 bits, or where it can't, FLOAT_DEPTH_FORMAT. Vulkan has every GPU do
/// one of the two, AMD's only the floats. ZAKURO_FLOAT_DEPTH set has the
/// floats wherever the GPU does them, to tell the two apart.
fn depth_format(instance: &ash::Instance, device: vk::PhysicalDevice) -> Option<vk::Format> {
    let draws_into = |format| {
        // SAFETY: a query on a GPU of the instance
        let features = unsafe { instance.get_physical_device_format_properties(device, format) }.optimal_tiling_features;
        features.contains(vk::FormatFeatureFlags::DEPTH_STENCIL_ATTACHMENT)
    };
    let mut formats = [DEPTH_FORMAT, FLOAT_DEPTH_FORMAT];
    if std::env::var_os("ZAKURO_FLOAT_DEPTH").is_some() {
        formats.reverse();
    }
    // Always preserve the v0.4.1 D24_UNORM_S8_UINT-first selection so existing
    // VkPipelineCache files stay valid across updates (especially on Switch NVK,
    // where switching to D32F_S8 invalidates every cached pipeline and causes a
    // massive NIR recompile storm). Drivers without depth blits use the GPU
    // `depth_downscale.comp` compute shader directly on D24_UNORM_S8_UINT.
    formats.into_iter().find(|&format| draws_into(format))
}

/// whether the renderer can draw on a GPU through a family of its queues,
/// which has to do compute as well, for display transfers.
pub(crate) fn can_render(instance: &ash::Instance, device: vk::PhysicalDevice, family: u32) -> bool {
    // SAFETY: as above
    let families = unsafe { instance.get_physical_device_queue_family_properties(device) };
    let both = vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE;
    families.get(family as usize).is_some_and(|f| f.queue_flags.contains(both)) && renders_on(instance, device)
}

/// Queries `VK_EXT_memory_budget` (when supported by the physical device) to
/// estimate available device-local VRAM for HD texture replacements alongside
/// other OS applications, falling back cleanly to `static_budget`.
fn query_vram_budget(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    has_memory_budget: bool,
    device_local_heap: Option<usize>,
    replaced_backed_bytes: u64,
    static_budget: u64,
) -> u64 {
    if !has_memory_budget {
        return static_budget;
    }
    let Some(heap_idx) = device_local_heap else {
        return static_budget;
    };
    let mut budget = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
    let mut props2 = vk::PhysicalDeviceMemoryProperties2::default().push_next(&mut budget);
    // SAFETY: `physical` belongs to `instance`, `VK_EXT_memory_budget` support
    // was verified via `enumerate_device_extension_properties`, and `budget`
    // outlives the call.
    unsafe { instance.get_physical_device_memory_properties2(physical, &mut props2) };
    let heap_budget = budget.heap_budget[heap_idx];
    let heap_usage = budget.heap_usage[heap_idx];
    if heap_budget == 0 {
        return static_budget;
    }
    let non_replaced_usage = heap_usage.saturating_sub(replaced_backed_bytes);
    let reserve = (heap_budget / 10).clamp(64 << 20, 256 << 20);
    let available = heap_budget
        .saturating_sub(non_replaced_usage)
        .saturating_sub(reserve);
    available.min(static_budget)
}

/// a device the renderer draws with, on a GPU can_render or pick chose,
/// with the extensions given besides its own. it owns the instance from then
/// on, destroying it when it goes, which stays the caller's when it fails.
pub(crate) fn render_device(
    entry: &ash::Entry,
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    family: u32,
    extra: &[*const std::ffi::c_char],
) -> Result<SharedDevice, String> {
    let priorities = [1.0];
    let queues = [vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&priorities)];
    // SAFETY: the physical device came from this instance
    let (supported, properties, available) = unsafe {
        (
            instance.get_physical_device_features(physical),
            instance.get_physical_device_properties(physical),
            instance.enumerate_device_extension_properties(physical).unwrap_or_default(),
        )
    };
    let instance_api = crate::device::query_instance_api_version(entry);
    let force_compat = crate::device::force_vk11_fallback();
    let effective_ver = if force_compat {
        vk::API_VERSION_1_1
    } else {
        properties.api_version.min(instance_api)
    };
    let mut use_compat_khr = effective_ver < vk::API_VERSION_1_3;
    if !use_compat_khr {
        let mut f13 = vk::PhysicalDeviceVulkan13Features::default();
        let mut features2 = vk::PhysicalDeviceFeatures2::default().push_next(&mut f13);
        unsafe { instance.get_physical_device_features2(physical, &mut features2) };
        if f13.dynamic_rendering != vk::TRUE || f13.synchronization2 != vk::TRUE {
            use_compat_khr = true;
        }
    }
    let use_push_descriptor = !force_compat && has_extension(&available, ash::khr::push_descriptor::NAME);
    let mut extensions = Vec::new();
    if use_push_descriptor {
        extensions.push(ash::khr::push_descriptor::NAME.as_ptr());
    }
    extensions.extend_from_slice(extra);
    crate::device::enable_portability_subset(instance, physical, &mut extensions);
    let wants_swapchain = extra.iter().any(|&ptr| {
        // SAFETY: `extra` contains valid static C string pointers from the caller.
        let name = unsafe { std::ffi::CStr::from_ptr(ptr) };
        name == ash::khr::swapchain::NAME
    });
    let fifo_latest_ready_ext = if wants_swapchain {
        crate::device::query_fifo_latest_ready_extension(instance, physical)
    } else {
        None
    };
    if let Some(ext) = fifo_latest_ready_ext {
        extensions.push(ext.as_ptr());
    }
    // a viewport depth range past 0..1, for the depth maps that need one:
    // without it those draws work their depth out in the fragment shader,
    // which turns the early depth test off for them. ZAKURO_DEPTH_IN_SHADER=1
    // keeps them there, to compare
    let unrestricted_depth = std::env::var_os("ZAKURO_DEPTH_IN_SHADER").is_none()
        && has_extension(&available, ash::ext::depth_range_unrestricted::NAME);
    if unrestricted_depth {
        extensions.push(ash::ext::depth_range_unrestricted::NAME.as_ptr());
    }
    if has_extension(&available, ash::ext::memory_budget::NAME) {
        extensions.push(ash::ext::memory_budget::NAME.as_ptr());
    }
    log::info!("depth ranges past 0..1 in the viewport: {unrestricted_depth}");
    let logic_ops = supported.logic_op == vk::TRUE;
    let has_aniso = supported.sampler_anisotropy == vk::TRUE;
    let tessellation_shader = supported.tessellation_shader == vk::TRUE
        && std::env::var_os("ZAKURO_NO_TESSELLATION").is_none();
    let max_anisotropy = if has_aniso { properties.limits.max_sampler_anisotropy } else { 1.0 };
    log::info!(
        "device features: depth clamp {}, geometry shaders {}, tessellation {}, shader clip distance {}, max anisotropy {:.0}x",
        supported.depth_clamp == vk::TRUE,
        supported.geometry_shader == vk::TRUE,
        tessellation_shader,
        supported.shader_clip_distance == vk::TRUE,
        max_anisotropy
    );
    let mut dynamic = dynamic_state(instance, physical, logic_ops);
    dynamic.depth_clamp =
        supported.depth_clamp == vk::TRUE && std::env::var_os("ZAKURO_PORTABLE_DEPTH").is_none();
    dynamic.libraries = links_libraries(instance, physical);
    if dynamic.libraries {
        extensions.push(ash::khr::pipeline_library::NAME.as_ptr());
        extensions.push(ash::ext::graphics_pipeline_library::NAME.as_ptr());
    }
    let mut library_state = vk::PhysicalDeviceGraphicsPipelineLibraryFeaturesEXT::default().graphics_pipeline_library(true);
    if dynamic.blend {
        extensions.push(ash::ext::extended_dynamic_state3::NAME.as_ptr());
    }
    if dynamic.logic_op {
        extensions.push(ash::ext::extended_dynamic_state2::NAME.as_ptr());
    }
    let mut blend_state = vk::PhysicalDeviceExtendedDynamicState3FeaturesEXT::default()
        .extended_dynamic_state3_color_blend_enable(true)
        .extended_dynamic_state3_color_blend_equation(true)
        .extended_dynamic_state3_color_write_mask(true)
        .extended_dynamic_state3_logic_op_enable(dynamic.logic_op);
    let mut logic_op_state = vk::PhysicalDeviceExtendedDynamicState2FeaturesEXT::default().extended_dynamic_state2_logic_op(true);
    // what the GPU shades counted along with its times
    let statistics = std::env::var_os("ZAKURO_GPU_TIMES").is_some() && supported.pipeline_statistics_query == vk::TRUE;
    let features = vk::PhysicalDeviceFeatures::default()
        .depth_clamp(dynamic.depth_clamp)
        .logic_op(logic_ops)
        .sampler_anisotropy(has_aniso)
        .tessellation_shader(tessellation_shader)
        .pipeline_statistics_query(statistics);

    let mut cache_control = !use_compat_khr;
    if use_compat_khr {
        extensions.push(ash::khr::dynamic_rendering::NAME.as_ptr());
        extensions.push(ash::khr::synchronization2::NAME.as_ptr());
        extensions.push(ash::ext::extended_dynamic_state::NAME.as_ptr());
        if effective_ver < vk::API_VERSION_1_2 {
            if has_extension(&available, ash::khr::create_renderpass2::NAME) {
                extensions.push(ash::khr::create_renderpass2::NAME.as_ptr());
            }
            if has_extension(&available, ash::khr::depth_stencil_resolve::NAME) {
                extensions.push(ash::khr::depth_stencil_resolve::NAME.as_ptr());
            }
        }
        if has_extension(&available, ash::ext::pipeline_creation_cache_control::NAME) {
            let mut supported_cache = vk::PhysicalDevicePipelineCreationCacheControlFeatures::default();
            let mut features2 = vk::PhysicalDeviceFeatures2::default().push_next(&mut supported_cache);
            unsafe { instance.get_physical_device_features2(physical, &mut features2) };
            if supported_cache.pipeline_creation_cache_control == vk::TRUE {
                extensions.push(ash::ext::pipeline_creation_cache_control::NAME.as_ptr());
                cache_control = true;
            }
        }
    }

    let mut features13 = vk::PhysicalDeviceVulkan13Features::default()
        .dynamic_rendering(true)
        .synchronization2(true)
        .pipeline_creation_cache_control(true);
    let mut khr_dyn_ren = vk::PhysicalDeviceDynamicRenderingFeatures::default().dynamic_rendering(true);
    let mut khr_sync2 = vk::PhysicalDeviceSynchronization2Features::default().synchronization2(true);
    let mut ext_eds = vk::PhysicalDeviceExtendedDynamicStateFeaturesEXT::default().extended_dynamic_state(true);
    let mut ext_cache_ctrl = vk::PhysicalDevicePipelineCreationCacheControlFeatures::default().pipeline_creation_cache_control(true);
    let mut fifo_latest_ready_feat = crate::device::PhysicalDevicePresentModeFifoLatestReadyFeatures {
        present_mode_fifo_latest_ready: vk::TRUE,
        ..Default::default()
    };

    let mut info = vk::DeviceCreateInfo::default()
        .queue_create_infos(&queues)
        .enabled_extension_names(&extensions)
        .enabled_features(&features);
    if use_compat_khr {
        info = info
            .push_next(&mut khr_dyn_ren)
            .push_next(&mut khr_sync2)
            .push_next(&mut ext_eds);
        if cache_control {
            info = info.push_next(&mut ext_cache_ctrl);
        }
    } else {
        info = info.push_next(&mut features13);
    }
    if dynamic.blend {
        info = info.push_next(&mut blend_state);
    }
    if dynamic.logic_op {
        info = info.push_next(&mut logic_op_state);
    }
    if dynamic.libraries {
        info = info.push_next(&mut library_state);
    }
    if fifo_latest_ready_ext.is_some() {
        info = info.push_next(&mut fifo_latest_ready_feat);
    }
    // SAFETY: the caller checked the device has all of this
    let device = unsafe { instance.create_device(physical, &info, None) }.map_err(vk_error("create a device"))?;
    // SAFETY: a queue the device was made with
    let queue = unsafe { device.get_device_queue(family, 0) };
    let (_entry, instance) = (entry.clone(), instance.clone());
    let compat = crate::device::VulkanCompatInfo {
        api_version: (
            vk::api_version_major(effective_ver),
            vk::api_version_minor(effective_ver),
        ),
        using_compat_fallback: use_compat_khr || !use_push_descriptor,
        using_descriptor_pool_fallback: !use_push_descriptor,
        custom_driver_name: crate::device::active_custom_driver_name(),
    };
    log::info!(
        "Vulkan renderer path: {} (push_descriptor={use_push_descriptor}, compat_khr={use_compat_khr}, cache_control={cache_control})",
        compat.summary()
    );
    Ok(SharedDevice {
        _entry,
        instance,
        physical,
        family,
        device,
        queue,
        queue_lock: Default::default(),
        logic_ops,
        statistics,
        unrestricted_depth,
        dynamic,
        max_anisotropy,
        compat,
        use_khr_dynamic_rendering: use_compat_khr,
        use_khr_synchronization2: use_compat_khr,
        use_ext_extended_dynamic_state: use_compat_khr,
        cache_control,
        use_push_descriptor,
        fifo_latest_ready: fifo_latest_ready_ext.is_some(),
        tessellation_shader,
    })
}

/// which of the blend state the device lets draws set as they go, none
/// with ZAKURO_STATIC_BLEND set, to compare the two.
fn dynamic_state(instance: &ash::Instance, physical: vk::PhysicalDevice, logic_ops: bool) -> Dynamic {
    if std::env::var_os("ZAKURO_STATIC_BLEND").is_some() {
        return Dynamic::default();
    }
    // SAFETY: the physical device came from this instance
    let available = unsafe { instance.enumerate_device_extension_properties(physical) }.unwrap_or_default();
    let has = |name: &std::ffi::CStr| available.iter().any(|e| e.extension_name_as_c_str() == Ok(name));
    let (three, two) = (has(ash::ext::extended_dynamic_state3::NAME), has(ash::ext::extended_dynamic_state2::NAME));
    let mut supported3 = vk::PhysicalDeviceExtendedDynamicState3FeaturesEXT::default();
    let mut supported2 = vk::PhysicalDeviceExtendedDynamicState2FeaturesEXT::default();
    {
        let mut features = vk::PhysicalDeviceFeatures2::default();
        if three {
            features = features.push_next(&mut supported3);
        }
        if two {
            features = features.push_next(&mut supported2);
        }
        // SAFETY: as above, with a chain of structures that live as long
        unsafe { instance.get_physical_device_features2(physical, &mut features) };
    }
    let blend = three
        && supported3.extended_dynamic_state3_color_blend_enable == vk::TRUE
        && supported3.extended_dynamic_state3_color_blend_equation == vk::TRUE
        && supported3.extended_dynamic_state3_color_write_mask == vk::TRUE;
    let logic_op = blend
        && logic_ops
        && two
        && supported2.extended_dynamic_state2_logic_op == vk::TRUE
        && supported3.extended_dynamic_state3_logic_op_enable == vk::TRUE;
    log::info!("blend state set as draws go: {blend}, logic op too: {logic_op}, so pipelines warm up at start: {blend}");
    Dynamic { depth_clamp: false, blend, logic_op, libraries: false }
}

/// whether the device makes pipelines out of libraries, with them linked
/// quickly, none with ZAKURO_NO_PIPELINE_LIBRARIES set, to compare.
fn links_libraries(instance: &ash::Instance, physical: vk::PhysicalDevice) -> bool {
    if std::env::var_os("ZAKURO_NO_PIPELINE_LIBRARIES").is_some() {
        return false;
    }
    // SAFETY: the physical device came from this instance
    let available = unsafe { instance.enumerate_device_extension_properties(physical) }.unwrap_or_default();
    let has = |name: &std::ffi::CStr| available.iter().any(|e| e.extension_name_as_c_str() == Ok(name));
    if !has(ash::ext::graphics_pipeline_library::NAME) || !has(ash::khr::pipeline_library::NAME) {
        log::info!("pipelines made whole: the device has no pipeline libraries");
        return false;
    }
    let mut supported = vk::PhysicalDeviceGraphicsPipelineLibraryFeaturesEXT::default();
    let mut properties = vk::PhysicalDeviceGraphicsPipelineLibraryPropertiesEXT::default();
    // SAFETY: as above, with structures that live as long
    unsafe {
        let mut features = vk::PhysicalDeviceFeatures2::default().push_next(&mut supported);
        instance.get_physical_device_features2(physical, &mut features);
        let mut all = vk::PhysicalDeviceProperties2::default().push_next(&mut properties);
        instance.get_physical_device_properties2(physical, &mut all);
    }
    let links = supported.graphics_pipeline_library == vk::TRUE;
    log::info!(
        "pipelines linked from libraries: {links}, linked fast: {}",
        properties.graphics_pipeline_library_fast_linking == vk::TRUE
    );
    links
}

/// a device of the renderer's own, on the GPU pick chooses.
pub(crate) fn own_device() -> Result<SharedDevice, String> {
    let entry = crate::device::load_vulkan_entry()?;
    let api_version = crate::device::query_instance_api_version(&entry);
    let app = vk::ApplicationInfo::default().application_name(c"zakuro").api_version(api_version);
    let mut extensions = Vec::new();
    let flags = crate::device::enable_portability_enumeration(&entry, &mut extensions);
    let layers = crate::device::validation_layers(&entry);
    let instance_info = vk::InstanceCreateInfo::default()
        .application_info(&app)
        .enabled_layer_names(&layers)
        .enabled_extension_names(&extensions)
        .flags(flags);
    // SAFETY: a plain instance with only loader-supported portability enumeration if present
    let instance = unsafe { entry.create_instance(&instance_info, None) }
        .map_err(vk_error("create an instance"))?;
    let made = pick(&instance).and_then(|(physical, family)| render_device(&entry, &instance, physical, family, &[]));
    if made.is_err() {
        // SAFETY: nothing made from the instance is left
        unsafe { instance.destroy_instance(None) };
    }
    made
}

/// the device to draw with and its graphics queue family, a discrete GPU
/// when there is one.
fn pick(instance: &ash::Instance) -> Result<(vk::PhysicalDevice, u32), String> {
    // SAFETY: queries on an instance we own
    let devices = unsafe { instance.enumerate_physical_devices() }.map_err(vk_error("list the GPUs"))?;
    let mut best: Option<(u32, vk::PhysicalDevice, u32)> = None;
    for device in devices {
        // SAFETY: as above
        let (properties, families) =
            unsafe { (instance.get_physical_device_properties(device), instance.get_physical_device_queue_family_properties(device)) };
        let Some(family) = families.iter().position(|f| f.queue_flags.contains(vk::QueueFlags::GRAPHICS)) else { continue };
        if !renders_on(instance, device) {
            continue;
        }
        let rank = match properties.device_type {
            vk::PhysicalDeviceType::DISCRETE_GPU => 0,
            vk::PhysicalDeviceType::INTEGRATED_GPU => 1,
            _ => 2,
        };
        if best.is_none_or(|(best, ..)| rank < best) {
            best = Some((rank, device, family as u32));
        }
    }
    best.map(|(_, device, family)| (device, family))
        .ok_or_else(|| "no GPU with Vulkan 1.3 or Vulkan 1.1+ compatibility extensions and a supported depth format".to_owned())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_pipelines_used_are_kept_and_read_back_as_they_were() {
        let mut fragment = [0; super::FRAGMENT_CONSTANTS];
        fragment[3] = 0xDEAD_BEEF;
        fragment[29] = 7;
        let keys = [
            super::PipelineKey { blend: Some(0x0123_4567), logic_op: None, mask: 0xF, depth: true, tess: false, vertex: super::VertexStage::Placed, fragment },
            super::PipelineKey {
                blend: None,
                logic_op: Some(crate::blend::LogicOp::Xor),
                mask: 0x7,
                depth: false,
                tess: true,
                vertex: super::VertexStage::Interpreted,
                fragment,
            },
        ];
        let dir = std::env::temp_dir().join(format!("zakuro keys {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cache = dir.join("title.bin");
        let bytes: Vec<u8> = keys.iter().chain(&keys).filter_map(super::key_bytes).flatten().collect();
        std::fs::write(super::keys_path(&cache), bytes).unwrap();
        assert_eq!(super::read_keys(&cache, true), keys, "each once, as written");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn translated_programs_and_their_pipelines_are_kept_and_read_back() {
        let dir = std::env::temp_dir().join(format!("zakuro programs {}", std::process::id()));
        let cache = dir.join("title.bin");
        let mut semantics = [0; super::SEMANTICS];
        semantics[0] = 4;
        semantics[23] = 0xFFFF_FFFF;
        let program: super::ProgramKey = (0x0123_4567_89AB_CDEF, 0x42, semantics);
        let programs = super::programs_dir(&cache);
        super::store_translation(&programs, &program, "void main() {}", &[0x0723_0203, 7, 9]);
        assert_eq!(super::read_translations(&programs), vec![(program, "void main() {}".to_owned(), vec![0x0723_0203, 7, 9])]);
        let mut fragment = [0; super::FRAGMENT_CONSTANTS];
        fragment[31] = 5;
        let key = super::PipelineKey { blend: None, logic_op: None, mask: 0xF, depth: true, tess: false, vertex: super::VertexStage::Interpreted, fragment };
        let record: Vec<u8> = super::key_bytes_as(&key, 2).into_iter().chain(super::program_key_bytes(&program)).collect();
        std::fs::write(super::translated_keys_path(&cache), [record.clone(), record].concat()).unwrap();
        assert_eq!(super::read_translated_keys(&cache), vec![(key, program)], "each once, as written");
        let _ = std::fs::remove_dir_all(&dir);
    }

    use super::*;

    /// a block gathered with the words of the last one staged is read from
    /// where that went, any other is staged anew, and nothing is read from
    /// a batch handed over.
    #[test]
    fn a_block_is_staged_again_only_when_its_words_change() {
        let mut block = Block::default();
        let gather = |block: &mut Block, words: &[u32]| {
            block.words.clear();
            block.words.extend_from_slice(words);
        };
        gather(&mut block, &[1, 2, 3]);
        assert_eq!(block.staged(), None, "nothing staged yet");
        block.staged_at(64);
        gather(&mut block, &[1, 2, 3]);
        assert_eq!(block.staged(), Some(64));
        gather(&mut block, &[1, 2, 4]);
        assert_eq!(block.staged(), None, "a word changed");
        block.staged_at(128);
        gather(&mut block, &[1, 2, 4]);
        assert_eq!(block.staged(), Some(128));
        gather(&mut block, &[1, 2, 3]);
        assert_eq!(block.staged(), None, "only the last block is kept");
        gather(&mut block, &[1, 2, 4]);
        block.at = None;
        assert_eq!(block.staged(), None, "the batch was handed over");
    }

    /// what a surface keeps of guest memory, through a pixel standing in for
    /// its shadow or not, is what the plain bytes would be, after uploads of
    /// memory of one pixel or not, fills over all of it or rows of it, and
    /// write-backs that have the bytes written out.
    #[test]
    fn a_pixel_standing_in_for_the_shadow_keeps_what_the_bytes_would() {
        let mut seed = 3u32;
        let mut random = move |range: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as usize % range
        };
        let kinds = [Kind::Color(ColorFormat::Rgba8), Kind::Color(ColorFormat::Rgb8), Kind::Color(ColorFormat::Rgb565), Kind::Depth(2), Kind::Depth(3), Kind::Depth(4)];
        for kind in kinds {
            let (width, height) = (16, 24);
            let nothing = Image { image: vk::Image::null(), memory: vk::DeviceMemory::null(), view: vk::ImageView::null(), depth_views: None };
            let mut surface = Surface {
                image: nothing,
                addr: 0,
                width,
                height,
                scale: 1,
                twin_scale: 1,
                kind,
                tiled: true,
                shadow: Vec::new(),
                pixel: None,
                checked: false,
                dirty: None,
                guarded: None,
                write_guarded: None,
                cleared: None,
                stale: None,
                capture: None,
                native: None,
                screen: None,
                upright: None,
                generation: 0,
                twin: None,
                twinned: false,
                twin_generation: 0,
                cleared_to: None,
                twin_upright: None,
                twin_init: [const { Vec::new() }; REPLAY_SLOTS],
                overdrawn_epoch: 0,
                overdrawn_rows: None,
                overdrawn_pair: None,
                depth_3d_draws: 0,
                paired_depth: None,
                depth_clear_value: 1.0,
                post_fx_applied: false,
            };
            let (size, bpp, row) = (surface.size() as usize, kind.bytes() as usize, surface.row_bytes() as usize);
            // the bytes the shadow stands for, none before the first upload
            let mut bytes: Option<Vec<u8>> = None;
            let mut pixel: Vec<u8> = vec![0; bpp];
            for step in 0..300 {
                // a pixel of its own, or the last one again
                if random(2) == 0 {
                    pixel = (0..bpp).map(|_| random(256) as u8).collect();
                }
                match random(5) {
                    0 | 1 => {
                        // an upload of memory, of one pixel or not
                        let mut uploaded = pixel.repeat(size / bpp);
                        if random(2) == 0 {
                            uploaded[random(size)] ^= 1 + random(255) as u8;
                        }
                        surface.keep(&uploaded);
                        bytes = Some(uploaded);
                    }
                    2 => {
                        // a fill over all of it
                        surface.keep_pixel(&pixel);
                        bytes = Some(pixel.repeat(size / bpp));
                    }
                    3 => {
                        // a fill over rows of tiles
                        let from = random(height as usize / 8) * 8;
                        let to = from + 8 * (1 + random((height as usize - from) / 8));
                        surface.keep_rows(from * row..to * row, &pixel);
                        if let Some(bytes) = &mut bytes {
                            bytes[from * row..to * row].copy_from_slice(&pixel.repeat((to - from) * row / bpp));
                        }
                    }
                    _ => {
                        // a write-back, which reads the bytes and changes rows
                        assert_eq!(*surface.shadow(), bytes.clone().unwrap_or_default(), "{kind:?} at step {step}");
                        if let Some(bytes) = &mut bytes {
                            let at = random(height as usize) * row;
                            let drawn: Vec<u8> = (0..row).map(|_| random(256) as u8).collect();
                            surface.shadow()[at..at + row].copy_from_slice(&drawn);
                            bytes[at..at + row].copy_from_slice(&drawn);
                        }
                    }
                }
                match &bytes {
                    Some(bytes) => {
                        assert!(surface.shadows(0..size, bytes), "{kind:?} at step {step}");
                        let mut changed = bytes.clone();
                        changed[random(size)] ^= 0x10;
                        assert!(!surface.shadows(0..size, &changed), "{kind:?} at step {step}");
                        // rows of it, as a screen shows them
                        let (first, rows) = (random(height as usize), random(4) + 1);
                        let rows = first * row..((first + rows) * row).min(size);
                        assert!(surface.shadows(rows.clone(), &bytes[rows.clone()]), "{kind:?} at step {step}");
                        let past = [&bytes[rows.start..], &bytes[..row]].concat();
                        assert!(!surface.shadows(rows.start..size + row, &past), "{kind:?} past the end");
                    }
                    None => assert!(!surface.shadows(0..size, &vec![0; size]), "{kind:?} before an upload"),
                }
            }
        }
    }

    /// the generic pipelines made at the start are every one a draw can ask
    /// for while the blend state is dynamic.
    #[test]
    fn the_generic_pipelines_made_at_the_start_are_all_a_draw_needs() {
        let made: QuickSet<PipelineKey> = generic_keys(true).into_iter().collect();
        let mut seed = 5u32;
        let mut random = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed
        };
        for _ in 0..1000 {
            let mut fragment: [u32; FRAGMENT_CONSTANTS] = std::array::from_fn(|_| random());
            // whether the draw is lit
            fragment[26] &= 1;
            for vertex in [VertexStage::Placed, VertexStage::Interpreted] {
                let key = PipelineKey { blend: None, logic_op: None, mask: 0xF, depth: random() & 1 != 0, tess: false, vertex, fragment };
                // as pipeline_for asks for it
                assert!(made.contains(&PipelineKey { fragment: generic(&key.fragment), ..key }));
            }
        }
    }

    /// a depth buffer scaled up and then down the way blits would comes back
    /// the same, and going down takes the middle of each square, the pixel
    /// a nearest blit takes.
    #[test]
    fn depth_scaled_up_and_down_comes_back_the_same() {
        let (width, height) = (5u32, 3u32);
        let words: Vec<u32> = (0..width * height).map(|i| 0x0100_0000 * (i % 3) + i * 0x1111).collect();
        let stencil: Vec<u8> = (0..width * height).map(|i| (i * 7) as u8).collect();
        for n in 1..=8 {
            let (up_words, up_stencil) = (scale_up(&words, width, height, n), scale_up(&stencil, width, height, n));
            assert_eq!(up_words.len(), (width * height * n * n) as usize);
            // each texel fills its square of n by n
            let scaled = (width * n) as usize;
            for (i, &word) in up_words.iter().enumerate() {
                let (x, y) = ((i % scaled) / n as usize, (i / scaled) / n as usize);
                assert_eq!(word, words[y * width as usize + x], "n {n}, texel {i}");
            }
            let mut data: Vec<u8> = up_words.iter().flat_map(|w| w.to_le_bytes()).collect();
            data.extend_from_slice(&up_stencil);
            let mut expected: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            expected.extend_from_slice(&stencil);
            assert_eq!(scale_down_depth(&data, width, height, n), expected, "n {n}");
        }
        // down, the middle of each square: x * n + n / 2, 4 * 3 + 2 at 4x
        let n = 4;
        let mut data = vec![0u8; (width * height * n * n * 5) as usize];
        let scaled = width * n;
        let at = (2 * n + n / 2) * scaled + 3 * n + n / 2;
        data[(at * 4) as usize..(at * 4 + 4) as usize].copy_from_slice(&0xABCDEFu32.to_le_bytes());
        data[(width * height * n * n * 4 + at) as usize] = 0x5A;
        let down = scale_down_depth(&data, width, height, n);
        let to = (2 * width + 3) as usize;
        assert_eq!(&down[to * 4..to * 4 + 4], &0xABCDEFu32.to_le_bytes());
        assert_eq!(down[(width * height) as usize * 4 + to], 0x5A);
    }

    /// every 24-bit depth held as a float comes back the same, and the
    /// floats go up as the depths do, so depth tests against them pass and
    /// fail as against the 24 bits.
    #[test]
    fn a_depth_held_as_a_float_comes_back_the_same() {
        let mut last = -1.0;
        for d24 in 0..=0xFF_FFFF {
            let float = float_depth(d24);
            assert!(float > last, "{d24:06X}");
            assert_eq!(d24_from_float(float), d24, "{d24:06X}");
            last = float;
        }
        assert_eq!(float_depth(0xFF_FFFF), 1.0);
    }

    /// depth.comp's way of making a float into 24 bits, in floats as the
    /// GPU works them, gives what d24_from_float does, for every float from
    /// a half to one, where the two ways part the most, a spread of those
    /// below, and those past either end.
    #[test]
    fn the_depth_shader_rounds_floats_as_the_cpu_does() {
        // as depth.comp has it
        let shader = |depth: f32| -> u32 {
            // !(depth > 0.0)
            if depth.is_nan() || depth <= 0.0 {
                return 0;
            }
            if depth >= 1.0 {
                return 0xFF_FFFF;
            }
            let scaled = depth * 16_777_216.0;
            let whole = scaled.floor();
            if depth >= 0.5 {
                return whole as u32 - (depth > 0.5) as u32;
            }
            whole as u32 + (scaled - whole > 0.5) as u32
        };
        let (half, one) = (0.5f32.to_bits(), 1.0f32.to_bits());
        let past = [-1.0, -0.0, f32::MIN_POSITIVE / 2.0, 1.0 + f32::EPSILON, 2.0, f32::INFINITY, f32::NEG_INFINITY, f32::NAN];
        for bits in (0..half).step_by(13).chain(half..=one).chain(past.map(f32::to_bits)) {
            let depth = f32::from_bits(bits);
            assert_eq!(shader(depth), d24_from_float(depth), "{depth:e}");
        }
    }

    #[test]
    fn libraries_part_panic_wakes_waiters() {
        let libraries = Arc::new(Libraries::default());
        let entered = Arc::new(std::sync::Barrier::new(2));
        let libs = libraries.clone();
        let gate = entered.clone();
        let panicker = std::thread::spawn(move || {
            let _ = libs.part(Part::Input(false, false), true, || {
                gate.wait();
                std::thread::sleep(std::time::Duration::from_millis(20));
                panic!("simulated compile panic");
            });
        });
        entered.wait();
        let got = libraries.part(Part::Input(false, false), true, || Ok(vk::Pipeline::null()));
        assert_eq!(got, Ok(vk::Pipeline::null()));
        assert!(panicker.join().is_err());
    }

    #[test]
    fn baked_kiu_pipeline_keys_decode_cleanly() {
        assert_eq!(KIU_USA_BAKED_KEYS.len() % KEY_BYTES, 0);
        let expected = KIU_USA_BAKED_KEYS.len() / KEY_BYTES;
        assert!(expected >= 400);
        let decoded = read_keys(std::path::Path::new("/nonexistent/0004000000030100.bin"), true);
        assert_eq!(decoded.len(), expected);
        assert!(decoded.iter().all(|k| k.vertex == VertexStage::Placed));
        let decoded_eur = read_keys(std::path::Path::new("/nonexistent/0004000000030200.bin"), true);
        assert_eq!(decoded_eur.len(), expected);
        let decoded_jpn = read_keys(std::path::Path::new("/nonexistent/0004000000030000.bin"), true);
        assert_eq!(decoded_jpn.len(), expected);
        // Drivers without dynamic blend (e.g. macOS MoltenVK) skip baked dynamic-blend keys.
        assert!(read_keys(std::path::Path::new("/nonexistent/0004000000030100.bin"), false).is_empty());
        assert!(read_keys(std::path::Path::new("/nonexistent/0004000000030200.bin"), false).is_empty());
        assert!(read_keys(std::path::Path::new("/nonexistent/0004000000030000.bin"), false).is_empty());
        // Non-KIU title should not receive KIU baked keys.
        assert!(read_keys(std::path::Path::new("/nonexistent/0004000000053F00.bin"), true).is_empty());
    }

    /// Serializes live Vulkan HD streaming tests so concurrent `vkCreateDevice`
    /// / `vkDestroyDevice` calls in the same test binary don't hit driver-level
    /// multi-instance lock contention.
    static HD_VK_TEST_LOCK: Mutex<()> = Mutex::new(());

    /// Helper: builds a synthetic single-level RGBA8 `pack::Picture` of `width x height`.
    fn synthetic_picture(width: u32, height: u32, fill: u8) -> Arc<crate::pack::Picture> {
        let len = (width as usize) * (height as usize) * 4;
        Arc::new(crate::pack::Picture {
            width,
            height,
            texels: vec![fill; len],
            levels: vec![crate::pack::Level { offset: 0, width, height }],
        })
    }

    /// Uploading 2,600+ distinct HD replacement textures succeeds on Vulkan
    /// while using only a tiny handful of 64 MiB `VkDeviceMemory` slabs
    /// (completely eliminating NVIDIA's old 1,792/4,096 per-texture allocation cap).
    /// Also verifies `clear_replaced()` cleanly frees every slab back to Vulkan.
    #[test]
    fn hd_slab_allocator_handles_2600_textures_in_a_handful_of_slabs() {
        let _guard = HD_VK_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let Ok(mut hw) = Hardware::new() else { return };
        // Share one 128x128 (64 KiB) Picture payload across 2,600 distinct hashes
        // so host RAM stays tiny while Vulkan allocates 2,600 distinct device-local images.
        let pic = synthetic_picture(128, 128, 0xAB);
        let count = 2600usize;
        for i in 0..count {
            let mat = Material::from_picture_for_test(0x1000_0000 + i as u64, pic.clone());
            // Reset per-batch pacing timer/counter when a batch fills up and submit,
            // mirroring real multi-frame streaming.
            if hw.replacing.0 >= REPLACING_TIME
                || hw.replacing.1 >= REPLACING_BYTES
                || hw.used > hw.ring_flush()
            {
                hw.submit().expect("submit batch during 2600-texture stream");
            }
            let uploaded = hw.replacement(&mat, (64, 64));
            assert!(
                uploaded.is_some(),
                "HD texture #{i} failed to upload (live={}, slabs={}, bytes={})",
                hw.replaced.len(),
                hw.replaced_slabs.vk_allocation_count(),
                hw.replaced_bytes
            );
        }
        hw.submit().expect("final submit");
        hw.wait().expect("final wait");

        assert_eq!(hw.replaced.len(), count, "all 2,600 HD textures must stay simultaneously resident");
        let allocs = hw.replaced_slabs.vk_allocation_count();
        assert!(
            allocs > 0 && allocs <= 16,
            "expected a handful of 64 MiB slabs for 2,600 x 64 KiB textures, got {allocs} VkDeviceMemory allocations"
        );
        assert_eq!(
            hw.replaced_slabs.allocated_bytes(),
            hw.replaced_bytes,
            "slab allocated bytes must match tracked replaced_bytes"
        );

        // Hot-reload / pack unload must reclaim every single slab back to Vulkan.
        hw.clear_replaced();
        assert!(hw.replaced.is_empty());
        assert!(hw.retired_replaced.is_empty());
        assert_eq!(hw.replaced_bytes, 0);
        assert_eq!(hw.replaced_slabs.vk_allocation_count(), 0);
        assert_eq!(hw.replaced_slabs.backed_bytes(), 0);
    }

    /// Under a tight 32 MiB simulated VRAM budget, streaming 50 x 1 MiB textures
    /// across batches MUST always load every batch's on-screen textures by
    /// evicting older off-screen textures on demand (with deferred destruction
    /// for in-flight batches), keeping slabs coalesced and tightly bounded.
    #[test]
    fn hd_evict_on_demand_under_tight_32mib_budget_never_stalls_and_coalesces_slabs() {
        let _guard = HD_VK_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let Ok(mut hw) = Hardware::new() else { return };
        let budget = 32 << 20;
        hw.replaced_budget = budget;
        hw.dynamic_replaced_budget = budget;

        // 512x512 RGBA8 = 1 MiB per texture. Stream 50 textures across 10 batches
        // (5 on-screen textures per batch) — well above the 32 MiB budget.
        let pic = synthetic_picture(512, 512, 0x7F);
        let batches = 10usize;
        let per_batch = 5usize;
        for b in 0..batches {
            let mut batch_hashes = Vec::with_capacity(per_batch);
            for j in 0..per_batch {
                let id = b * per_batch + j;
                let hash = 0x2000_0000 + id as u64;
                batch_hashes.push(hash);
                let mat = Material::from_picture_for_test(hash, pic.clone());
                // Ensure per-batch pacing doesn't mask eviction behavior in this test.
                hw.replacing = (std::time::Duration::ZERO, 0);
                let res = hw.replacement(&mat, (256, 256));
                assert!(
                    res.is_some(),
                    "batch {b} texture #{id} must load by evicting older off-screen textures (live={}, bytes={} MiB)",
                    hw.replaced.len(),
                    hw.replaced_bytes >> 20
                );
            }
            // All textures used in the current batch must remain resident (never evicted mid-batch).
            for &hash in &batch_hashes {
                assert!(
                    hw.replaced.contains_key(&hash),
                    "current batch {b} texture {hash:#x} was evicted prematurely"
                );
            }
            assert!(
                hw.replaced_bytes <= budget + (1 << 20),
                "live replaced_bytes ({}) must stay bounded near 32 MiB budget",
                hw.replaced_bytes
            );
            hw.submit().expect("submit eviction test batch");
        }
        hw.wait().expect("wait for all eviction test batches");
        hw.drain_retired_replaced();

        assert!(
            hw.retired_replaced.is_empty(),
            "all deferred retired images must be destroyed after GPU wait"
        );
        assert!(
            hw.replaced.len() < batches * per_batch,
            "older off-screen textures must have been evicted under 32 MiB budget"
        );
        assert!(
            hw.replaced_slabs.slab_count() <= 2,
            "slabs must coalesce and stay tightly bounded (got {} slabs)",
            hw.replaced_slabs.slab_count()
        );
        assert_eq!(
            hw.replaced_slabs.allocated_bytes(),
            hw.replaced_bytes,
            "zero leaked slab allocations after eviction churn"
        );

        // Also verify OOM recovery proactively evicts off-screen textures and trims budget.
        let before_bytes = hw.replaced_bytes;
        hw.recover_from_picture_oom(4 << 20);
        assert!(
            hw.replaced_bytes < before_bytes,
            "OOM recovery must evict cached off-screen textures (before={before_bytes}, after={})",
            hw.replaced_bytes
        );
        assert!(hw.retired_replaced.is_empty(), "OOM recovery must flush deferred retirements");
        assert!(hw.replaced_oom_cap.is_some(), "OOM recovery must install a temporary budget cap");

        hw.clear_replaced();
        assert_eq!(hw.replaced_slabs.vk_allocation_count(), 0);
        assert_eq!(hw.replaced_slabs.backed_bytes(), 0);
    }

    /// Large (> RING_PICTURE) textures reuse a single growable staging buffer
    /// across completed batches and release it automatically once idle.
    #[test]
    fn hd_large_texture_reuses_staging_buffer_and_frees_when_idle() {
        let _guard = HD_VK_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let Ok(mut hw) = Hardware::new() else { return };
        // 2048x2048 RGBA8 = 16 MiB + 1 mip? Use 2048x2560 = 20 MiB (> RING_PICTURE = 16 MiB).
        let pic = synthetic_picture(2048, 2560, 0x33);
        assert!(pic.texels.len() as u64 > RING_PICTURE);

        let mat1 = Material::from_picture_for_test(0x3000_0001, pic.clone());
        assert!(hw.replacement(&mat1, (512, 512)).is_some());
        assert_eq!(hw.picture_staging.len(), 1);
        let first_buf = hw.picture_staging[0].1.buffer;
        hw.submit().expect("submit large upload 1");
        hw.wait().expect("wait large upload 1");

        // Second >16 MiB upload after batch 1 finished must reuse the exact same VkBuffer!
        let mat2 = Material::from_picture_for_test(0x3000_0002, pic);
        assert!(hw.replacement(&mat2, (512, 512)).is_some());
        assert_eq!(hw.picture_staging.len(), 1);
        assert_eq!(hw.picture_staging[0].1.buffer, first_buf, "must reuse completed large staging buffer");
        hw.submit().expect("submit large upload 2");
        hw.wait().expect("wait large upload 2");

        // Advance past REPLACED_IDLE batches and run housekeeping -> staging buffer must be freed.
        hw.batch += REPLACED_IDLE + 2;
        hw.let_go_of_pictures();
        assert!(hw.picture_staging.is_empty(), "idle large staging buffer must be freed");

        hw.clear_replaced();
        assert_eq!(hw.replaced_slabs.vk_allocation_count(), 0);
    }

    /// An HD replacement `vk::ImageView` referenced by `replay_slots` (active or
    /// building frame tape) MUST NEVER be evicted or destroyed during budget
    /// eviction, OOM recovery, or mid-replay `submit()` -> `let_go_of_pictures()`
    /// (even when `replay_between()` has temporarily `mem::take`n `slot.ops`).
    #[test]
    fn hd_replay_active_pins_replaced_views_against_eviction_and_mid_replay_submit() {
        let _guard = HD_VK_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let Ok(mut hw) = Hardware::new() else { return };
        let pic = synthetic_picture(512, 512, 0x55);
        let pinned_hash = 0x4000_0001u64;
        let unpinned_hash = 0x4000_0002u64;

        let mat_pinned = Material::from_picture_for_test(pinned_hash, pic.clone());
        let mat_unpinned = Material::from_picture_for_test(unpinned_hash, pic);
        let (pinned_view, _) = hw.replacement(&mat_pinned, (256, 256)).expect("upload pinned");
        let _ = hw.replacement(&mat_unpinned, (256, 256)).expect("upload unpinned");
        hw.submit().expect("submit batch");
        hw.wait().expect("wait batch");

        // Record a ReplayOp::Draw referencing `pinned_view` in `replay_slots[0]`.
        let recorded = Recorded {
            color: 0,
            depth: None,
            pipeline: vk::Pipeline::null(),
            viewport: vk::Viewport::default(),
            scissor: vk::Rect2D::default(),
            cull: vk::CullModeFlags::NONE,
            depth_test: false,
            depth_compare: vk::CompareOp::ALWAYS,
            depth_write: false,
            stencil_test: false,
            stencil: (0, 0),
            writable: true,
            blend_constants: [0.0; 4],
            blend: None,
            color_mask: 0xF,
            logic_op: None,
            views: [pinned_view, hw.blank.view, hw.blank.view],
            samplers: [hw.default_sampler; 3],
            pbr_views: [hw.blank.view; 3],
            pbr_sampler: hw.default_sampler,
            uniforms: 0,
            tables: 0,
            shaded: None,
            translated_vertex: false,
            placed: (0, 0),
            count: 3,
        };
        hw.replay_slots[0].ops.push(ReplayOp::Draw {
            recorded,
            delta: None,
            base_shading: Vec::new(),
            placed_lerp: None,
        });
        hw.replay_active = Some(0);

        // Simulate rapid high-FPS replay advancing `batch` well past `REPLACED_IDLE`.
        hw.batch += REPLACED_IDLE + 50;
        hw.replaced_budget = 512 << 10; // tighter than a single 1 MiB texture
        hw.dynamic_replaced_budget = 512 << 10;

        // 1. On-demand eviction must evict `unpinned_hash` but keep `pinned_hash`.
        hw.evict_replaced_to_budget(0);
        assert!(hw.replaced.contains_key(&pinned_hash), "replay-pinned view must never be evicted");
        assert!(!hw.replaced.contains_key(&unpinned_hash), "unpinned view should be evicted");

        // 2. OOM recovery must still protect `pinned_hash`.
        hw.recover_from_picture_oom(4 << 20);
        assert!(hw.replaced.contains_key(&pinned_hash), "OOM recovery must not evict replay-pinned view");

        // 3. Mid-replay `let_go_of_pictures()` while `replay_slots[0].ops` is temporarily
        //    taken out (as in `replay_between()`) must NOT evict `pinned_hash`!
        let taken_ops = std::mem::take(&mut hw.replay_slots[0].ops);
        hw.replaying = true;
        hw.let_go_of_pictures();
        hw.replaying = false;
        hw.replay_slots[0].ops = taken_ops;
        assert!(
            hw.replaced.contains_key(&pinned_hash),
            "mid-replay submit/let_go_of_pictures must not evict images when slot.ops is taken"
        );

        // 4. Once replay releases the slot, eviction cleanly frees `pinned_hash` and its slab.
        hw.replay_active = None;
        hw.replay_slots[0].reset_recording();
        hw.evict_replaced_to_budget(0);
        assert!(!hw.replaced.contains_key(&pinned_hash), "unpinned view must evict cleanly");
        assert_eq!(hw.replaced_slabs.vk_allocation_count(), 0, "empty slab must be reclaimed");
    }

    /// Multi-submit replay (`RING_FLUSH` firing between Left Eye and Right Eye
    /// `DisplayTransfer`s) increments `self.batch` mid-replay. Both Left and Right
    /// `twin_upright` images are stamped with the same `replay_gen`, so `replay_image()`
    /// and `replay_pixels()` must succeed for BOTH eyes!
    #[test]
    fn stereo_replay_multi_submit_preserves_left_eye_via_replay_gen() {
        let Ok(device) = own_device() else { return };
        let mut hw = Hardware::with_device(Arc::new(device), true, None).expect("hardware");
        hw.set_replay_mode(true);
        hw.set_twins(true);

        const W: u32 = 16;
        const H: u32 = 16;
        const SRC_L: u32 = 0x0010_0000;
        const SRC_R: u32 = 0x0011_0000;
        const OUT_L: u32 = 0x0020_0000;
        const OUT_R: u32 = 0x0021_0000;
        let red_pixel = [220u8, 30, 40, 255];
        let green_pixel = [30u8, 210, 50, 255];

        struct Mem(Vec<u8>);
        impl GpuMemory for Mem {
            fn read(&mut self, addr: u32, out: &mut [u8]) {
                let start = addr as usize;
                for (i, b) in out.iter_mut().enumerate() {
                    *b = self.0.get(start + i).copied().unwrap_or(0);
                }
            }
            fn write(&mut self, addr: u32, data: &[u8]) {
                let start = addr as usize;
                if start + data.len() <= self.0.len() {
                    self.0[start..start + data.len()].copy_from_slice(data);
                }
            }
        }
        let mut mem = Mem(vec![0u8; 0x0030_0000]);
        let fill_tiled = |mem: &mut Mem, base: u32, rgba: [u8; 4]| {
            let mut enc = [0u8; 4];
            ColorFormat::Rgba8.encode(rgba, &mut enc);
            for i in 0..(W * H) as usize {
                let at = base as usize + i * 4;
                mem.0[at..at + 4].copy_from_slice(&enc);
            }
        };
        fill_tiled(&mut mem, SRC_L, red_pixel);
        fill_tiled(&mut mem, SRC_R, green_pixel);

        hw.begin().expect("begin");
        let src_l = hw.surface(&mut mem, SRC_L, (W, H), Kind::Color(ColorFormat::Rgba8), true).expect("src_l");
        let src_r = hw.surface(&mut mem, SRC_R, (W, H), Kind::Color(ColorFormat::Rgba8), true).expect("src_r");
        // Snapshot both sources into replay slot 0 (`cleared_to == None`) and stage a dummy ring copy so `buffer.is_some()`.
        hw.replay_ensure_twin(src_l).expect("twin src_l");
        hw.replay_ensure_twin(src_r).expect("twin src_r");
        let _ = hw.stage(64, 16).expect("stage");
        hw.replay_slots[hw.replay_build].batch_dirty = true;

        let mk_xfer = |input: u32, output: u32| Transfer {
            input,
            output,
            input_width: W,
            output_width: W,
            output_height: H,
            copy: (W, H),
            scale: (1, 1),
            flip: false,
            input_linear: false,
            output_tiled: false,
            input_format: ColorFormat::Rgba8,
            output_format: ColorFormat::Rgba8,
        };
        assert!(hw.display_transfer(&mut mem, &mk_xfer(SRC_L, OUT_L)).expect("xfer L"));
        assert!(hw.display_transfer(&mut mem, &mk_xfer(SRC_R, OUT_R)).expect("xfer R"));

        let screen_l = hw.screen(OUT_L, (W, H), W, ColorFormat::Rgba8, &[]).expect("screen_l");
        let screen_r = hw.screen(OUT_R, (W, H), W, ColorFormat::Rgba8, &[]).expect("screen_r");
        assert!(hw.commit_replay_frame(), "commit stereo replay");

        // Force a mid-replay batch boundary between Left Eye's DisplayTransfer and Right Eye's
        // by verifying `replay_between_ops` with a mid-stream `submit()` (simulated via `used > RING_FLUSH`
        // before a second draw or explicit submit).
        let slot_idx = hw.replay_active.expect("active slot");
        let ops = std::mem::take(&mut hw.replay_slots[slot_idx].ops);
        assert!(ops.iter().filter(|op| matches!(op, ReplayOp::DisplayTransfer { .. })).count() == 2);
        // Split ops right after Left Eye's DisplayTransfer and manually bump `self.batch` via `submit()`
        // inside the same `replay_gen` window to verify multi-submit `replay_gen` acceptance.
        hw.replaying = true;
        hw.replay_gen = hw.replay_gen.wrapping_add(1).max(1);
        let first_xfer = ops.iter().position(|op| matches!(op, ReplayOp::DisplayTransfer { .. })).unwrap();
        let saved_gen = hw.replay_gen;
        // Run Left Eye ops in batch B, submit (incrementing batch to B+1), then run Right Eye ops in B+1!
        hw.replay_gen = saved_gen - 1; // `replay_between_ops` increments once -> saved_gen
        assert!(hw.replay_between_ops(slot_idx, &ops[..=first_xfer], 0.5).expect("left ops"));
        let left_batch = hw.replay_batch.unwrap();
        hw.replay_gen = saved_gen - 1; // keep same `replay_gen` across the mid-replay submit!
        assert!(hw.replay_between_ops(slot_idx, &ops[first_xfer + 1..], 0.5).expect("right ops"));
        let right_batch = hw.replay_batch.unwrap();
        hw.replaying = false;
        hw.replay_slots[slot_idx].ops = ops;

        assert!(right_batch > left_batch, "mid-replay submit must advance batch ({left_batch} -> {right_batch})");
        assert!(
            hw.replay_image(screen_l).expect("replay_image L").is_some(),
            "Left Eye replay_image must remain valid after mid-replay batch submit"
        );
        assert!(
            hw.replay_image(screen_r).expect("replay_image R").is_some(),
            "Right Eye replay_image must be valid"
        );
        let (px_l, _) = hw.replay_pixels(screen_l).expect("replay_pixels L");
        let (px_r, _) = hw.replay_pixels(screen_r).expect("replay_pixels R");
        assert_eq!(&px_l[0..4], &red_pixel, "Left Eye pixels must match red");
        assert_eq!(&px_r[0..4], &green_pixel, "Right Eye pixels must match green");
    }

    /// When Left and Right eyes reuse the SAME render target with `cleared_to == None`
    /// (with an untwin between eyes), `Surface::twin_init[slot_idx]` must keep distinct
    /// snapshots (`init_index = 0` and `init_index = 1`) so Right Eye never overwrites
    /// Left Eye's snapshot.
    #[test]
    fn stereo_replay_multiple_twin_init_snapshots_per_slot_do_not_overwrite() {
        let Ok(device) = own_device() else { return };
        let mut hw = Hardware::with_device(Arc::new(device), true, None).expect("hardware");
        hw.set_replay_mode(true);
        hw.set_twins(true);

        const W: u32 = 16;
        const H: u32 = 16;
        const SHARED: u32 = 0x0010_0000;
        const OUT_L: u32 = 0x0020_0000;
        const OUT_R: u32 = 0x0021_0000;
        let left_color = [240u8, 40, 20, 255];
        let right_color = [20u8, 80, 245, 255];

        struct Mem(Vec<u8>);
        impl GpuMemory for Mem {
            fn read(&mut self, addr: u32, out: &mut [u8]) {
                let start = addr as usize;
                for (i, b) in out.iter_mut().enumerate() {
                    *b = self.0.get(start + i).copied().unwrap_or(0);
                }
            }
            fn write(&mut self, addr: u32, data: &[u8]) {
                let start = addr as usize;
                if start + data.len() <= self.0.len() {
                    self.0[start..start + data.len()].copy_from_slice(data);
                }
            }
        }
        let mut mem = Mem(vec![0u8; 0x0030_0000]);
        let write_solid = |mem: &mut Mem, base: u32, rgba: [u8; 4]| {
            let mut enc = [0u8; 4];
            ColorFormat::Rgba8.encode(rgba, &mut enc);
            for i in 0..(W * H) as usize {
                let at = base as usize + i * 4;
                mem.0[at..at + 4].copy_from_slice(&enc);
            }
        };

        // Pass 1 (Left Eye): upload left_color into SHARED (cleared_to == None), snapshot 0, transfer to OUT_L.
        write_solid(&mut mem, SHARED, left_color);
        hw.begin().expect("begin");
        let shared = hw.surface(&mut mem, SHARED, (W, H), Kind::Color(ColorFormat::Rgba8), true).expect("shared");
        assert!(hw.surfaces[shared].cleared_to.is_none());
        hw.replay_ensure_twin(shared).expect("snapshot 0");
        let _ = hw.stage(64, 16).expect("stage");
        hw.replay_slots[hw.replay_build].batch_dirty = true;
        let xfer_l = Transfer {
            input: SHARED,
            output: OUT_L,
            input_width: W,
            output_width: W,
            output_height: H,
            copy: (W, H),
            scale: (1, 1),
            flip: false,
            input_linear: false,
            output_tiled: false,
            input_format: ColorFormat::Rgba8,
            output_format: ColorFormat::Rgba8,
        };
        assert!(hw.display_transfer(&mut mem, &xfer_l).expect("xfer L"));

        // Untwin SHARED and change its pixels via memory upload (`cleared_to == None`) for Right Eye!
        hw.replay_untwin(shared);
        hw.surfaces[shared].checked = false;
        hw.surfaces[shared].cleared_to = None;
        write_solid(&mut mem, SHARED, right_color);
        hw.begin().expect("begin right eye");
        let shared2 = hw.surface(&mut mem, SHARED, (W, H), Kind::Color(ColorFormat::Rgba8), true).expect("shared reload");
        assert_eq!(shared, shared2);
        assert!(hw.surfaces[shared].cleared_to.is_none());
        hw.replay_ensure_twin(shared).expect("snapshot 1");
        assert_eq!(
            hw.surfaces[shared].twin_init[hw.replay_build].len(),
            2,
            "second untwin/retwin in same slot must allocate a second twin_init snapshot"
        );
        let xfer_r = Transfer { output: OUT_R, ..xfer_l };
        assert!(hw.display_transfer(&mut mem, &xfer_r).expect("xfer R"));

        let screen_l = hw.screen(OUT_L, (W, H), W, ColorFormat::Rgba8, &[]).expect("screen_l");
        let screen_r = hw.screen(OUT_R, (W, H), W, ColorFormat::Rgba8, &[]).expect("screen_r");
        assert!(hw.commit_replay_frame(), "commit");
        assert!(hw.replay_between(0.5).expect("replay"));
        let (px_l, _) = hw.replay_pixels(screen_l).expect("px_l");
        let (px_r, _) = hw.replay_pixels(screen_r).expect("px_r");
        assert_eq!(&px_l[0..4], &left_color, "Left Eye snapshot 0 must NOT be overwritten by Right Eye");
        assert_eq!(&px_r[0..4], &right_color, "Right Eye snapshot 1 must hold right_color");
    }

    /// Top-screen linear transfers (`240x400`) must still produce `twin_upright`
    /// even when the source surface was not twinned (e.g. a static/HUD-only eye pass
    /// in Stereo 3D) so both eyes stay synchronized in `twin_upright`.
    #[test]
    fn stereo_top_screen_transfer_syncs_static_eye_twin_upright() {
        let Ok(device) = own_device() else { return };
        let mut hw = Hardware::with_device(Arc::new(device), true, None).expect("hardware");
        hw.set_replay_mode(true);
        hw.set_twins(true);

        const W: u32 = 240;
        const H: u32 = 400;
        const SRC_STATIC: u32 = 0x0010_0000;
        const OUT_RIGHT: u32 = 0x0020_0000;
        let cyan = [20u8, 220, 230, 255];

        struct Mem(Vec<u8>);
        impl GpuMemory for Mem {
            fn read(&mut self, addr: u32, out: &mut [u8]) {
                let start = addr as usize;
                for (i, b) in out.iter_mut().enumerate() {
                    *b = self.0.get(start + i).copied().unwrap_or(0);
                }
            }
            fn write(&mut self, addr: u32, data: &[u8]) {
                let start = addr as usize;
                if start + data.len() <= self.0.len() {
                    self.0[start..start + data.len()].copy_from_slice(data);
                }
            }
        }
        let mut mem = Mem(vec![0u8; 0x0030_0000]);
        let mut enc = [0u8; 4];
        ColorFormat::Rgba8.encode(cyan, &mut enc);
        for i in 0..(W * H) as usize {
            let at = SRC_STATIC as usize + i * 4;
            mem.0[at..at + 4].copy_from_slice(&enc);
        }

        hw.begin().expect("begin");
        let src = hw.surface(&mut mem, SRC_STATIC, (W, H), Kind::Color(ColorFormat::Rgba8), true).expect("src");
        // Notice: `src` is NOT twinned (simulating zero moving draws on this eye)!
        assert!(!hw.replay_slots[hw.replay_build].is_twinned(src));
        let _ = hw.stage(64, 16).expect("stage");
        hw.replay_slots[hw.replay_build].batch_dirty = true;

        let xfer = Transfer {
            input: SRC_STATIC,
            output: OUT_RIGHT,
            input_width: W,
            output_width: W,
            output_height: H,
            copy: (W, H),
            scale: (1, 1),
            flip: false,
            input_linear: false,
            output_tiled: false,
            input_format: ColorFormat::Rgba8,
            output_format: ColorFormat::Rgba8,
        };
        assert!(hw.display_transfer(&mut mem, &xfer).expect("static top-screen transfer"));
        let screen = hw.screen(OUT_RIGHT, (W, H), W, ColorFormat::Rgba8, &[]).expect("screen");
        assert!(hw.commit_replay_frame(), "commit");
        assert!(hw.replay_between(0.5).expect("replay"));
        assert!(
            hw.replay_image(screen).expect("replay_image").is_some(),
            "static top-screen eye must still expose twin_upright during replay"
        );
        let (px, _) = hw.replay_pixels(screen).expect("replay_pixels");
        assert_eq!(&px[0..4], &cyan);
    }

    #[test]
    fn staging_ring_starts_small_and_grows_on_demand() {
        let _guard = HD_VK_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let Ok(mut hw) = Hardware::new() else { return };
        assert_eq!(hw.ring.size, RING_INITIAL);
        assert_eq!(hw.ring_target_size, RING_INITIAL);
        for slot in &hw.free {
            assert_eq!(slot.ring.size, RING_INITIAL);
        }
        // A single staging request larger than RING_INITIAL on an empty batch lazily doubles the ring.
        hw.used = 0;
        let big = RING_INITIAL + 4096;
        let off = hw.stage(big, 16).expect("grow ring on demand");
        assert_eq!(off, 0);
        assert_eq!(hw.ring.size, RING_INITIAL * 2);
        assert_eq!(hw.ring_target_size, RING_INITIAL * 2);
    }

    #[test]
    fn twin_and_replay_post_fx_keep_sampled_depth_and_match_real_frame() {
        let _guard = HD_VK_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let Ok(device) = own_device() else { return };
        let mut hw = Hardware::with_device(Arc::new(device), true, None).expect("hardware");
        if !hw.depth_post_fx_sampled {
            return;
        }
        // Simulate desktop Vulkan (depth_blits=true -> depth_samples=false, depth_post_fx_sampled=true).
        hw.depth_samples = false;

        let saved_cfg = crate::post_fx_config();
        let saved_mode = crate::post_fx_scene_mode();
        let mut cfg = crate::PostFxConfig::from_preset(crate::PostFxPreset::Cinematic);
        cfg.shadow_mode = crate::ShadowMode::Full3d;
        cfg.dof_mode = crate::DofMode::Off;
        crate::set_post_fx_config(cfg);
        crate::set_post_fx_scene_mode(crate::PostFxSceneMode::LandBattle);

        struct Mem(Vec<u8>);
        impl GpuMemory for Mem {
            fn read(&mut self, addr: u32, out: &mut [u8]) {
                let start = addr as usize;
                let n = out.len().min(self.0.len().saturating_sub(start));
                out[..n].copy_from_slice(&self.0[start..start + n]);
            }
            fn write(&mut self, addr: u32, data: &[u8]) {
                let start = addr as usize;
                if start + data.len() <= self.0.len() {
                    self.0[start..start + data.len()].copy_from_slice(data);
                }
            }
        }
        const W: u32 = 240;
        const H: u32 = 400;
        const COLOR_ADDR: u32 = 0x0000_0000;
        const DEPTH_ADDR: u32 = 0x0010_0000;
        const OUT_ADDR: u32 = 0x0020_0000;
        let mut mem = Mem(vec![0u8; 0x0030_0000]);
        let mut px_color = [0u8; 4];
        ColorFormat::Rgba8.encode([160, 190, 210, 255], &mut px_color);
        for i in 0..(W * H) as usize {
            let at = COLOR_ADDR as usize + i * 4;
            mem.0[at..at + 4].copy_from_slice(&px_color);
            // Mid-range 24-bit depth (0x800000 -> ~0.5) so scene is valid 3D geometry.
            let dat = DEPTH_ADDR as usize + i * 4;
            mem.0[dat..dat + 4].copy_from_slice(&[0x00, 0x00, 0x80, 0x00]);
        }

        // 1. Test 60 FPS `make_twin` path (`twins = true, replay_mode = false`) + `apply_post_fx_for_addr`.
        hw.set_replay_mode(false);
        hw.set_twins(true);
        hw.begin().expect("begin");
        let color_idx = hw.surface(&mut mem, COLOR_ADDR, (W, H), Kind::Color(ColorFormat::Rgba8), true).expect("color");
        let depth_idx = hw.surface(&mut mem, DEPTH_ADDR, (W, H), Kind::Depth(4), true).expect("depth");
        hw.make_twin(color_idx).expect("make_twin color");
        hw.make_twin(depth_idx).expect("make_twin depth");
        assert!(
            hw.surfaces[depth_idx].twin.as_ref().and_then(|t| t.depth_views).is_some(),
            "make_twin depth buffer must retain SAMPLED depth_views when depth_post_fx_sampled is true"
        );
        hw.surfaces[color_idx].depth_3d_draws = 12;
        hw.surfaces[color_idx].paired_depth = Some((depth_idx, DepthMap { scale: -1.0, offset: 0.0, w_buffer: false }, false));

        hw.apply_post_fx_for_addr(COLOR_ADDR).expect("apply_post_fx_for_addr");
        assert!(hw.surfaces[color_idx].post_fx_applied);

        let xfer = Transfer {
            input: COLOR_ADDR,
            output: OUT_ADDR,
            input_width: W,
            output_width: W,
            output_height: H,
            copy: (W, H),
            scale: (1, 1),
            flip: false,
            input_linear: false,
            output_tiled: false,
            input_format: ColorFormat::Rgba8,
            output_format: ColorFormat::Rgba8,
        };
        assert!(hw.display_transfer(&mut mem, &xfer).expect("display_transfer 60fps"));
        let screen = hw.screen(OUT_ADDR, (W, H), W, ColorFormat::Rgba8, &[]).expect("screen 60fps");
        let (real_px, _) = hw.upright_pixels(screen, false).expect("real pixels");
        let (twin_px, _) = hw.upright_pixels(screen, true).expect("twin pixels");
        let max_diff_60 = real_px.iter().zip(&twin_px).map(|(&a, &b)| a.abs_diff(b)).max().unwrap_or(0);
        assert!(
            max_diff_60 <= 2,
            "60 FPS twin frame Post-FX diverged from real frame (max_diff={max_diff_60}) — 30 Hz strobe regression!"
        );
        // Confirm Post-FX actually transformed the raw [160, 190, 210] pixels (not a no-op bypass!).
        assert_ne!(&real_px[0..3], &[160, 190, 210], "real frame should be post-processed");

        // 2. Test high-FPS `replay_ensure_twin` + `ReplayOp::PostFx` path (`replay_mode = true`).
        let mut hw2 = Hardware::with_device(Arc::new(own_device().expect("device 2")), true, None).expect("hardware 2");
        hw2.depth_samples = false;
        hw2.set_replay_mode(true);
        hw2.set_twins(true);
        hw2.begin().expect("begin 2");
        let c2 = hw2.surface(&mut mem, COLOR_ADDR, (W, H), Kind::Color(ColorFormat::Rgba8), true).expect("color 2");
        let d2 = hw2.surface(&mut mem, DEPTH_ADDR, (W, H), Kind::Depth(4), true).expect("depth 2");
        hw2.replay_ensure_twin(c2).expect("replay twin color");
        hw2.replay_ensure_twin(d2).expect("replay twin depth");
        assert!(
            hw2.surfaces[d2].twin.as_ref().and_then(|t| t.depth_views).is_some(),
            "replay_ensure_twin depth buffer must retain SAMPLED depth_views when depth_post_fx_sampled is true"
        );
        hw2.surfaces[c2].depth_3d_draws = 12;
        hw2.surfaces[c2].paired_depth = Some((d2, DepthMap { scale: -1.0, offset: 0.0, w_buffer: false }, false));
        hw2.apply_post_fx_for_addr(COLOR_ADDR).expect("apply_post_fx_for_addr replay");
        let _ = hw2.stage(64, 16).expect("stage");
        hw2.replay_slots[hw2.replay_build].batch_dirty = true;
        assert!(hw2.display_transfer(&mut mem, &xfer).expect("display_transfer replay"));
        let screen2 = hw2.screen(OUT_ADDR, (W, H), W, ColorFormat::Rgba8, &[]).expect("screen replay");
        assert!(hw2.commit_replay_frame(), "commit replay");
        assert!(hw2.replay_between(0.5).expect("replay_between"));
        let (real_px2, _) = hw2.upright_pixels(screen2, false).expect("real pixels 2");
        let (rep_px2, _) = hw2.replay_pixels(screen2).expect("replay pixels 2");
        let max_diff_replay = real_px2.iter().zip(&rep_px2).map(|(&a, &b)| a.abs_diff(b)).max().unwrap_or(0);
        assert!(
            max_diff_replay <= 2,
            "High-FPS replay Post-FX diverged from real frame (max_diff={max_diff_replay})!"
        );

        crate::set_post_fx_config(saved_cfg);
        crate::set_post_fx_scene_mode(saved_mode);
    }
}


/// says, now and then, which of display_transfer's checks sent a transfer to the CPU.
fn transfer_refused(site: u32, t: &Transfer) {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    if N.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 100 == 0 {
        log::info!(
            target: "zakuro_gpu::diag",
            "display transfer to the CPU (check {site}): in {:08x} {}x? {:?} linear {} -> out {:08x} {}x{} {:?} tiled {} copy {:?} flip {} scale {:?}",
            t.input, t.input_width, t.input_format, t.input_linear, t.output, t.output_width, t.output_height, t.output_format, t.output_tiled, t.copy, t.flip, t.scale
        );
    }
}

/// whether draws that test depth without writing it test it, see
/// ZAKURO_DEPTH_TEST_NOWRITE.
fn nowrite_tests() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("ZAKURO_DEPTH_TEST_NOWRITE").map_or(true, |v| v != "0"))
}
