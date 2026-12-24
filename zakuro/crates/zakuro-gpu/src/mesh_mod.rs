//! Non-destructive engine-level 3D Mesh Replacement & Export (`mesh_mod`).
//!
//! Enables loading high-poly replacement Wavefront `.obj` meshes (with `.json` register-layout
//! metadata sidecars) from `portable/mods/<title_id>/meshes/` and any enabled managed mod's
//! `meshes/` folder without modifying the game ROM.
//!
//! Also supports exporting live 3D meshes seen during gameplay via `ZAKURO_DUMP_MESHES=<dir>`
//! so artists and tools (`tools/upgrade_mesh.py`) can inspect, subdivide, or remodel iconic
//! low-poly 3DS assets while preserving exact object-space coordinates, normals, UVs, and
//! per-vertex baked lighting colors.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use crate::shader::{Vec4, INPUT_REGISTERS};

/// Active global mesh mod registry populated by `zakuro-core` when loading a title.
static GLOBAL_MESH_MODS: RwLock<Option<Arc<MeshModRegistry>>> = RwLock::new(None);

/// Installs (or clears) the active title's 3D mesh replacement registry.
pub fn set_mesh_mod_registry(registry: Option<Arc<MeshModRegistry>>) {
    if let Ok(mut guard) = GLOBAL_MESH_MODS.write() {
        *guard = registry;
    }
}

/// Returns the active 3D mesh replacement registry, if any mods are loaded or mesh dumping is active.
pub fn mesh_mod_registry() -> Option<Arc<MeshModRegistry>> {
    if let Ok(guard) = GLOBAL_MESH_MODS.read() {
        if let Some(reg) = guard.as_ref() {
            return Some(reg.clone());
        }
    }
    // Even if no mod folder was registered, allow `ZAKURO_DUMP_MESHES` or `ZAKURO_MESH_DIR` standalone.
    static ENV_ONLY: OnceLock<Option<Arc<MeshModRegistry>>> = OnceLock::new();
    ENV_ONLY
        .get_or_init(|| {
            let extra_dir = std::env::var_os("ZAKURO_MESH_DIR").map(PathBuf::from);
            let dump_dir = std::env::var_os("ZAKURO_DUMP_MESHES").map(PathBuf::from);
            if extra_dir.is_none() && dump_dir.is_none() {
                return None;
            }
            let dirs: Vec<PathBuf> = extra_dir.into_iter().collect();
            MeshModRegistry::open_many(&dirs).map(Arc::new)
        })
        .clone()
}

/// Metadata describing how an original PICA200 3D mesh maps `.obj` channels onto vertex shader
/// input registers `v0..v15`. Written alongside exported `.obj` files and read when loading
/// replacement meshes.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct MeshMeta {
    /// Canonical 64-bit geometry fingerprint (`{:016X}`).
    pub mesh_hash: String,
    /// Original triangle index count (`3 * tris`).
    pub index_count: usize,
    /// Original unique vertex count.
    pub vertex_count: usize,
    /// Bitmask of vertex shader input registers read by this draw.
    pub registers_mask: u32,
    /// Input register carrying object-space vertex position (`v`).
    pub pos_reg: usize,
    /// Optional input register carrying vertex normal (`vn`), plus original magnitude scale
    /// (e.g., `127.0` for `i8` normals, `32767.0` for `i16` normals, `1.0` for `f32`).
    pub nrm_reg: Option<usize>,
    #[serde(default = "default_one")]
    pub nrm_scale: f32,
    /// Optional input register carrying primary texture coordinate (`vt`).
    pub uv0_reg: Option<usize>,
    /// Optional input register carrying per-vertex color (`# vc r g b a`).
    pub color_reg: Option<usize>,
    /// Optional input register carrying secondary UV (`# vt2 u v`).
    pub uv1_reg: Option<usize>,
    /// Any additional per-vertex registers preserved via `# vr <reg> x y z w` (such as
    /// skeletal skinning bone indices `v7`, bone weights `v8`, or tangents `v2`).
    #[serde(default)]
    pub extra_regs: Vec<usize>,
    /// Default `[x, y, z, w]` fallback values for all 16 input registers (preserves shader
    /// expectations for constant registers such as bone weights or fixed vertex tints).
    pub reg_defaults: [[f32; 4]; INPUT_REGISTERS],
    /// Informative texture0 name & hash seen when this mesh was dumped (not required for matching).
    #[serde(default)]
    pub tex0_name: String,
    #[serde(default)]
    pub tex0_hash: String,
    /// Object-space bounding box size `[dx, dy, dz]` (diagnostic).
    #[serde(default)]
    pub bbox_size: [f32; 3],
    /// How many times this mesh hash was drawn during the capture session.
    #[serde(default = "default_one_u32")]
    pub draw_count: u32,
}

fn default_one() -> f32 {
    1.0
}
fn default_one_u32() -> u32 {
    1
}

/// A parsed, GPU-ready high-poly replacement mesh keyed by its original geometry hash.
pub struct ReplacementMesh {
    pub hash: u64,
    pub meta: MeshMeta,
    /// Per-vertex `[Vec4; INPUT_REGISTERS]` ready to pack into any draw's active register slice.
    pub vertices: Vec<[Vec4; INPUT_REGISTERS]>,
    /// Triangle list indices (`0..vertices.len()`).
    pub indices: Vec<u32>,
    /// Optional source file path for diagnostics.
    pub source_path: PathBuf,
}

impl ReplacementMesh {
    /// Packs the active `registers` into contiguous `[f32; 4]` slots matching `Inputs::Decoded`.
    pub fn pack_for_registers(&self, registers: &[usize], out_bytes: &mut [u8]) {
        let mut chunks = out_bytes.as_chunks_mut::<16>().0.iter_mut();
        for v in &self.vertices {
            for &reg in registers {
                let Some(slot) = chunks.next() else {
                    return;
                };
                let [x, y, z, w] = v[reg].map(f32::to_le_bytes);
                *slot = [
                    x[0], x[1], x[2], x[3], y[0], y[1], y[2], y[3], z[0], z[1], z[2], z[3], w[0],
                    w[1], w[2], w[3],
                ];
            }
        }
    }
}

/// Registry holding all loaded custom `.obj` replacement meshes + optional live mesh dumper.
pub struct MeshModRegistry {
    replacements: HashMap<u64, Arc<ReplacementMesh>>,
    dump_dir: Option<PathBuf>,
    dump_state: Mutex<DumpState>,
}

#[derive(Default)]
struct DumpState {
    dumped: HashSet<u64>,
    counts: HashMap<u64, u32>,
}

impl MeshModRegistry {
    /// Scans `dirs` in priority order (index 0 wins on hash collision) for `mesh_<HEX>.obj`
    /// paired with `mesh_<HEX>.json` metadata files. Also honors `ZAKURO_MESH_DIR` and
    /// `ZAKURO_DUMP_MESHES` environment overrides.
    pub fn open_many(dirs: &[PathBuf]) -> Option<Self> {
        let mut all_dirs: Vec<PathBuf> = Vec::new();
        if let Some(env_dir) = std::env::var_os("ZAKURO_MESH_DIR").map(PathBuf::from) {
            if env_dir.is_dir() {
                all_dirs.push(env_dir);
            }
        }
        for d in dirs {
            if d.is_dir() && !all_dirs.contains(d) {
                all_dirs.push(d.clone());
            }
        }
        let dump_dir = std::env::var_os("ZAKURO_DUMP_MESHES")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let disabled = std::env::var("ZAKURO_NO_MESH_MODS")
            .ok()
            .as_deref()
            .is_some_and(|v| matches!(v.trim(), "1" | "true" | "yes"));

        let mut replacements: HashMap<u64, Arc<ReplacementMesh>> = HashMap::new();
        if !disabled {
            for dir in &all_dirs {
                Self::scan_dir(dir, &mut replacements);
            }
        }
        if replacements.is_empty() && dump_dir.is_none() {
            return None;
        }
        if !replacements.is_empty() {
            log::info!(
                "mesh_mod: loaded {} high-poly replacement 3D mesh(es) from {} dir(s)",
                replacements.len(),
                all_dirs.len()
            );
        }
        if let Some(ref d) = dump_dir {
            let _ = std::fs::create_dir_all(d);
            log::info!("mesh_mod: live 3D mesh dumping active -> {}", d.display());
        }
        Some(Self {
            replacements,
            dump_dir,
            dump_state: Mutex::new(DumpState::default()),
        })
    }

    fn scan_dir(dir: &Path, out: &mut HashMap<u64, Arc<ReplacementMesh>>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            if path.is_dir() {
                Self::scan_dir(&path, out);
                continue;
            }
            if !path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("obj"))
            {
                continue;
            }
            let meta_path = path.with_extension("json");
            if !meta_path.is_file() {
                continue;
            }
            match load_replacement_mesh(&path, &meta_path) {
                Ok(mesh) => {
                    if !out.contains_key(&mesh.hash) {
                        log::info!(
                            "mesh_mod: registered {} ({} tris -> {} tris, {})",
                            mesh.meta.mesh_hash,
                            mesh.meta.index_count / 3,
                            mesh.indices.len() / 3,
                            path.file_name().and_then(|n| n.to_str()).unwrap_or("")
                        );
                        out.insert(mesh.hash, Arc::new(mesh));
                    }
                }
                Err(err) => {
                    log::warn!("mesh_mod: skipping {}: {err}", path.display());
                }
            }
        }
    }

    pub fn is_dumping(&self) -> bool {
        self.dump_dir.is_some()
    }

    pub fn replacement_count(&self) -> usize {
        self.replacements.len()
    }

    pub fn get(&self, hash: u64) -> Option<&Arc<ReplacementMesh>> {
        self.replacements.get(&hash)
    }

    /// Dumps a decoded live 3D mesh once (and updates draw counts) when `ZAKURO_DUMP_MESHES` is set.
    pub fn maybe_dump(
        &self,
        hash: u64,
        registers_mask: u32,
        registers: &[usize],
        decoded_verts: &[[Vec4; INPUT_REGISTERS]],
        indices: &[u32],
        field_counts: &[u32; INPUT_REGISTERS],
        tex0_name: &str,
        tex0_hash: u64,
    ) {
        let Some(ref dump_dir) = self.dump_dir else {
            return;
        };
        let should_write = {
            let Ok(mut st) = self.dump_state.lock() else {
                return;
            };
            *st.counts.entry(hash).or_insert(0) += 1;
            st.dumped.insert(hash)
        };
        if !should_write {
            return;
        }
        if let Err(err) = write_dumped_mesh(
            dump_dir,
            hash,
            registers_mask,
            registers,
            decoded_verts,
            indices,
            field_counts,
            tex0_name,
            tex0_hash,
        ) {
            log::warn!("mesh_mod: failed to dump {:016X}: {err}", hash);
        }
    }
}

/// Decodes a single raw PICA200 vertex attribute (`ty`: 0=i8, 1=u8, 2=i16, 3=f32),
/// matching `glsl.rs::component` and `shade.vert` bit-for-bit.
#[inline]
pub fn decode_raw_attr(
    array_bytes: &[u8],
    vertex_index: usize,
    stride: u32,
    offset: u32,
    ty: u32,
    count: u32,
    default: Vec4,
) -> Vec4 {
    let mut val = default;
    if count == 0 {
        return val;
    }
    let elem_size: usize = match ty {
        3 => 4,
        2 => 2,
        _ => 1,
    };
    let base = vertex_index
        .saturating_mul(stride as usize)
        .saturating_add(offset as usize);
    let n = (count as usize).min(4);
    for c in 0..n {
        let at = base + c * elem_size;
        let Some(slice) = array_bytes.get(at..at + elem_size) else {
            break;
        };
        val[c] = match ty {
            0 => slice[0] as i8 as f32,
            1 => slice[0] as f32,
            2 => i16::from_le_bytes([slice[0], slice[1]]) as f32,
            _ => f32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]),
        };
    }
    val
}

/// Computes a deterministic, transform-independent 64-bit FNV-1a fingerprint from
/// a mesh's topology and object-space vertex positions (quantized to `1e-2` so
/// identical static/rigid 3D assets hash identically across every draw instance).
pub fn compute_mesh_hash(
    registers_mask: u32,
    indices: &[u32],
    pos_fn: impl Fn(usize) -> [f32; 3],
    max_vert_plus_one: usize,
) -> u64 {
    const OFFSET: u64 = 0xCBF2_9CE4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01B3;
    let mut h = OFFSET;
    let mut mix_u32 = |v: u32| {
        for b in v.to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(PRIME);
        }
    };
    mix_u32(registers_mask);
    mix_u32(indices.len() as u32);
    mix_u32(max_vert_plus_one as u32);

    // Sample up to 96 vertices evenly across the vertex buffer for O(1) speed + zero collisions.
    let v_count = max_vert_plus_one;
    let step = (v_count / 96).max(1);
    let mut idx = 0usize;
    while idx < v_count {
        let p = pos_fn(idx);
        for c in p {
            let q = if c.is_finite() {
                (c * 100.0).round().clamp(-2e9, 2e9) as i32
            } else {
                0
            };
            mix_u32(q as u32);
        }
        idx += step;
    }
    // Also hash the first 48 indices + last 16 indices to disambiguate sub-meshes sharing a VBO.
    for &i in indices.iter().take(48) {
        mix_u32(i);
    }
    if indices.len() > 48 {
        for &i in &indices[indices.len() - 16..] {
            mix_u32(i);
        }
    }
    h
}

/// Automatically detects which input registers represent normal, UV0, color, and UV1
/// from decoded per-vertex values and PICA field component counts.
fn classify_registers(
    registers: &[usize],
    verts: &[[Vec4; INPUT_REGISTERS]],
    field_counts: &[u32; INPUT_REGISTERS],
) -> (usize, Option<usize>, f32, Option<usize>, Option<usize>, Option<usize>, [[f32; 4]; INPUT_REGISTERS]) {
    let pos_reg = 0usize;
    let mut reg_defaults = [[0.0f32; 4]; INPUT_REGISTERS];
    for r in 0..INPUT_REGISTERS {
        if !verts.is_empty() {
            let mut sum = [0.0f64; 4];
            for v in verts {
                for c in 0..4 {
                    sum[c] += v[r][c] as f64;
                }
            }
            let inv = 1.0 / verts.len() as f64;
            reg_defaults[r] = [
                (sum[0] * inv) as f32,
                (sum[1] * inv) as f32,
                (sum[2] * inv) as f32,
                (sum[3] * inv) as f32,
            ];
        }
    }

    let mut nrm_reg = None;
    let mut nrm_scale = 1.0f32;
    let mut uv0_reg = None;
    let mut uv1_reg = None;
    let mut color_reg = None;

    for &r in registers {
        if r == pos_reg {
            continue;
        }
        let fc = field_counts[r];
        if fc == 2 {
            if uv0_reg.is_none() {
                uv0_reg = Some(r);
            } else if uv1_reg.is_none() {
                uv1_reg = Some(r);
            }
        } else if fc == 3 && nrm_reg.is_none() {
            // Check whether register length is nearly constant (signature of unit/fixed-point normals).
            let mut lens: Vec<f32> = verts
                .iter()
                .map(|v| {
                    let x = v[r][0];
                    let y = v[r][1];
                    let z = v[r][2];
                    (x * x + y * y + z * z).sqrt()
                })
                .filter(|&l| l.is_finite() && l > 1e-3)
                .collect();
            if !lens.is_empty() {
                lens.sort_by(|a, b| a.total_cmp(b));
                let med = lens[lens.len() / 2];
                let mean: f32 = lens.iter().sum::<f32>() / lens.len() as f32;
                let var: f32 = lens.iter().map(|l| (l - mean) * (l - mean)).sum::<f32>() / lens.len() as f32;
                let cv = var.sqrt() / mean.max(1e-4);
                if cv < 0.35 && med > 0.25 {
                    nrm_reg = Some(r);
                    nrm_scale = med;
                }
            }
        } else if fc == 4 && color_reg.is_none() {
            color_reg = Some(r);
        }
    }

    (pos_reg, nrm_reg, nrm_scale, uv0_reg, color_reg, uv1_reg, reg_defaults)
}

#[allow(clippy::too_many_arguments)]
fn write_dumped_mesh(
    dir: &Path,
    hash: u64,
    registers_mask: u32,
    registers: &[usize],
    verts: &[[Vec4; INPUT_REGISTERS]],
    indices: &[u32],
    field_counts: &[u32; INPUT_REGISTERS],
    tex0_name: &str,
    tex0_hash: u64,
) -> Result<(), String> {
    if verts.is_empty() || indices.len() < 3 {
        return Ok(());
    }
    let (pos_reg, nrm_reg, nrm_scale, uv0_reg, color_reg, uv1_reg, reg_defaults) =
        classify_registers(registers, verts, field_counts);

    let mut bmin = [f32::INFINITY; 3];
    let mut bmax = [f32::NEG_INFINITY; 3];
    for v in verts {
        for c in 0..3 {
            bmin[c] = bmin[c].min(v[pos_reg][c]);
            bmax[c] = bmax[c].max(v[pos_reg][c]);
        }
    }
    let bbox_size = [
        (bmax[0] - bmin[0]).max(0.0),
        (bmax[1] - bmin[1]).max(0.0),
        (bmax[2] - bmin[2]).max(0.0),
    ];

    let hash_str = format!("{hash:016X}");
    let obj_path = dir.join(format!("mesh_{hash_str}.obj"));
    let meta_path = dir.join(format!("mesh_{hash_str}.json"));

    let mut obj = String::with_capacity(verts.len() * 64 + indices.len() * 16);
    use std::fmt::Write;
    let _ = writeln!(obj, "# KIU Recompiled Live 3D Mesh Dump (hash={hash_str}, tex={tex0_name})");
    for v in verts {
        let p = v[pos_reg];
        let _ = writeln!(obj, "v {:.6} {:.6} {:.6}", p[0], p[1], p[2]);
    }
    if let Some(ur) = uv0_reg {
        for v in verts {
            let t = v[ur];
            let _ = writeln!(obj, "vt {:.6} {:.6}", t[0], t[1]);
        }
    }
    if let Some(nr) = nrm_reg {
        let inv_s = if nrm_scale > 1e-4 { 1.0 / nrm_scale } else { 1.0 };
        for v in verts {
            let n = [v[nr][0] * inv_s, v[nr][1] * inv_s, v[nr][2] * inv_s];
            let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            let (nx, ny, nz) = if l > 1e-5 { (n[0] / l, n[1] / l, n[2] / l) } else { (0.0, 1.0, 0.0) };
            let _ = writeln!(obj, "vn {:.6} {:.6} {:.6}", nx, ny, nz);
        }
    }
    if let Some(cr) = color_reg {
        for v in verts {
            let c = v[cr];
            let _ = writeln!(obj, "# vc {:.4} {:.4} {:.4} {:.4}", c[0], c[1], c[2], c[3]);
        }
    }
    if let Some(u2r) = uv1_reg {
        for v in verts {
            let t = v[u2r];
            let _ = writeln!(obj, "# vt2 {:.6} {:.6}", t[0], t[1]);
        }
    }
    // Preserve any additional varying per-vertex registers (e.g., skeletal bone indices v7,
    // bone weights v8, tangents v2) so skinned 3D characters & weapons can be replaced cleanly!
    let mut extra_regs: Vec<usize> = Vec::new();
    for &r in registers {
        if r == pos_reg
            || Some(r) == nrm_reg
            || Some(r) == uv0_reg
            || Some(r) == color_reg
            || Some(r) == uv1_reg
        {
            continue;
        }
        let first = verts[0][r];
        let varies = verts.iter().any(|v| {
            (0..4).any(|c| (v[r][c] - first[c]).abs() > 1e-5)
        });
        if varies {
            extra_regs.push(r);
            for v in verts {
                let q = v[r];
                let _ = writeln!(obj, "# vr {r} {:.5} {:.5} {:.5} {:.5}", q[0], q[1], q[2], q[3]);
            }
        }
    }
    let has_uv = uv0_reg.is_some();
    let has_nrm = nrm_reg.is_some();
    for tri in indices.chunks_exact(3) {
        let fmt_idx = |i: u32| -> String {
            let idx = i + 1;
            match (has_uv, has_nrm) {
                (true, true) => format!("{idx}/{idx}/{idx}"),
                (true, false) => format!("{idx}/{idx}"),
                (false, true) => format!("{idx}//{idx}"),
                (false, false) => format!("{idx}"),
            }
        };
        let _ = writeln!(obj, "f {} {} {}", fmt_idx(tri[0]), fmt_idx(tri[1]), fmt_idx(tri[2]));
    }

    let meta = MeshMeta {
        mesh_hash: hash_str,
        index_count: indices.len(),
        vertex_count: verts.len(),
        registers_mask,
        pos_reg,
        nrm_reg,
        nrm_scale,
        uv0_reg,
        color_reg,
        uv1_reg,
        extra_regs,
        reg_defaults,
        tex0_name: tex0_name.to_owned(),
        tex0_hash: format!("{tex0_hash:016X}"),
        bbox_size,
        draw_count: 1,
    };
    let json = serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?;
    std::fs::write(&obj_path, obj).map_err(|e| e.to_string())?;
    std::fs::write(&meta_path, json).map_err(|e| e.to_string())?;
    Ok(())
}

/// Parses a Wavefront `.obj` + `.json` sidecar into a pre-baked GPU-ready `ReplacementMesh`.
pub fn load_replacement_mesh(obj_path: &Path, meta_path: &Path) -> Result<ReplacementMesh, String> {
    let meta_text = std::fs::read_to_string(meta_path)
        .map_err(|e| format!("read {}: {e}", meta_path.display()))?;
    let meta: MeshMeta = serde_json::from_str(&meta_text)
        .map_err(|e| format!("parse {}: {e}", meta_path.display()))?;
    let hash = u64::from_str_radix(meta.mesh_hash.trim_start_matches("0x"), 16)
        .map_err(|e| format!("invalid mesh_hash '{}': {e}", meta.mesh_hash))?;

    let obj_text = std::fs::read_to_string(obj_path)
        .map_err(|e| format!("read {}: {e}", obj_path.display()))?;

    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut texcoords: Vec<[f32; 2]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut colors: Vec<[f32; 4]> = Vec::new();
    let mut uv1s: Vec<[f32; 2]> = Vec::new();
    let mut extra_vals: HashMap<usize, Vec<[f32; 4]>> = HashMap::new();

    let mut unique_map: HashMap<(i32, i32, i32), u32> = HashMap::new();
    let mut vertices: Vec<[Vec4; INPUT_REGISTERS]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();

    let resolve_idx = |raw: i32, len: usize| -> Option<usize> {
        if raw > 0 {
            let i = (raw - 1) as usize;
            (i < len).then_some(i)
        } else if raw < 0 {
            let off = (-raw) as usize;
            (off <= len).then(|| len - off)
        } else {
            None
        }
    };

    for line in obj_text.lines() {
        let s = line.trim();
        if s.is_empty() {
            continue;
        }
        if let Some(rest) = s.strip_prefix("# vc ") {
            let vals: Vec<f32> = rest
                .split_whitespace()
                .filter_map(|t| t.parse::<f32>().ok())
                .collect();
            if vals.len() >= 4 {
                colors.push([vals[0], vals[1], vals[2], vals[3]]);
            }
            continue;
        }
        if let Some(rest) = s.strip_prefix("# vt2 ") {
            let vals: Vec<f32> = rest
                .split_whitespace()
                .filter_map(|t| t.parse::<f32>().ok())
                .collect();
            if vals.len() >= 2 {
                uv1s.push([vals[0], vals[1]]);
            }
            continue;
        }
        if let Some(rest) = s.strip_prefix("# vr ") {
            let mut it = rest.split_whitespace();
            if let Some(reg) = it.next().and_then(|t| t.parse::<usize>().ok()) {
                if reg < INPUT_REGISTERS {
                    let vals: Vec<f32> = it.filter_map(|t| t.parse::<f32>().ok()).collect();
                    if vals.len() >= 4 {
                        extra_vals
                            .entry(reg)
                            .or_default()
                            .push([vals[0], vals[1], vals[2], vals[3]]);
                    }
                }
            }
            continue;
        }
        if s.starts_with('#') {
            continue;
        }
        let mut parts = s.split_whitespace();
        let Some(tag) = parts.next() else { continue };
        match tag {
            "v" => {
                let x = parts.next().and_then(|t| t.parse::<f32>().ok()).unwrap_or(0.0);
                let y = parts.next().and_then(|t| t.parse::<f32>().ok()).unwrap_or(0.0);
                let z = parts.next().and_then(|t| t.parse::<f32>().ok()).unwrap_or(0.0);
                positions.push([x, y, z]);
            }
            "vt" => {
                let u = parts.next().and_then(|t| t.parse::<f32>().ok()).unwrap_or(0.0);
                let v = parts.next().and_then(|t| t.parse::<f32>().ok()).unwrap_or(0.0);
                texcoords.push([u, v]);
            }
            "vn" => {
                let x = parts.next().and_then(|t| t.parse::<f32>().ok()).unwrap_or(0.0);
                let y = parts.next().and_then(|t| t.parse::<f32>().ok()).unwrap_or(1.0);
                let z = parts.next().and_then(|t| t.parse::<f32>().ok()).unwrap_or(0.0);
                normals.push([x, y, z]);
            }
            "f" => {
                let mut poly: Vec<u32> = Vec::new();
                for tok in parts {
                    let mut segs = tok.split('/');
                    let vi = segs.next().and_then(|t| t.parse::<i32>().ok()).unwrap_or(0);
                    let ti = segs
                        .next()
                        .filter(|t| !t.is_empty())
                        .and_then(|t| t.parse::<i32>().ok())
                        .unwrap_or(0);
                    let ni = segs
                        .next()
                        .filter(|t| !t.is_empty())
                        .and_then(|t| t.parse::<i32>().ok())
                        .unwrap_or(0);
                    let Some(pi) = resolve_idx(vi, positions.len()) else {
                        continue;
                    };
                    let t_idx = resolve_idx(ti, texcoords.len()).map_or(-1, |i| i as i32);
                    let n_idx = resolve_idx(ni, normals.len()).map_or(-1, |i| i as i32);
                    let key = (pi as i32, t_idx, n_idx);
                    let vert_id = match unique_map.get(&key) {
                        Some(&id) => id,
                        None => {
                            let mut regs = meta.reg_defaults;
                            let p = positions[pi];
                            regs[meta.pos_reg] = [p[0], p[1], p[2], 1.0];
                            if let (Some(ur), true) = (meta.uv0_reg, t_idx >= 0) {
                                let t = texcoords[t_idx as usize];
                                regs[ur] = [t[0], t[1], 0.0, 1.0];
                            }
                            if let (Some(nr), true) = (meta.nrm_reg, n_idx >= 0) {
                                let n = normals[n_idx as usize];
                                let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                                let s = if l > 1e-5 { meta.nrm_scale / l } else { meta.nrm_scale };
                                regs[nr] = [n[0] * s, n[1] * s, n[2] * s, 1.0];
                            }
                            if let Some(cr) = meta.color_reg {
                                if let Some(&c) = colors.get(pi) {
                                    regs[cr] = c;
                                }
                            }
                            if let Some(u2r) = meta.uv1_reg {
                                if let Some(&u2) = uv1s.get(pi) {
                                    regs[u2r] = [u2[0], u2[1], 0.0, 1.0];
                                }
                            }
                            for (&er, list) in &extra_vals {
                                if let Some(&val) = list.get(pi) {
                                    regs[er] = val;
                                }
                            }
                            let id = vertices.len() as u32;
                            vertices.push(regs);
                            unique_map.insert(key, id);
                            id
                        }
                    };
                    poly.push(vert_id);
                }
                for k in 1..poly.len().saturating_sub(1) {
                    indices.push(poly[0]);
                    indices.push(poly[k]);
                    indices.push(poly[k + 1]);
                }
            }
            _ => {}
        }
    }

    if vertices.is_empty() || indices.len() < 3 {
        return Err(format!("{} contained no valid triangles", obj_path.display()));
    }

    Ok(ReplacementMesh {
        hash,
        meta,
        vertices,
        indices,
        source_path: obj_path.to_path_buf(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_attr_decoding_matches_pica_types() {
        // i8 (-127, 64, 127)
        let bytes = [0x81u8, 0x40, 0x7F, 0x00];
        let v = decode_raw_attr(&bytes, 0, 4, 0, 0, 3, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(v, [-127.0, 64.0, 127.0, 1.0]);

        // i16 (-1000, 2000)
        let mut i16_bytes = Vec::new();
        i16_bytes.extend_from_slice(&(-1000i16).to_le_bytes());
        i16_bytes.extend_from_slice(&(2000i16).to_le_bytes());
        let v2 = decode_raw_attr(&i16_bytes, 0, 4, 0, 2, 2, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(v2, [-1000.0, 2000.0, 0.0, 1.0]);

        // f32
        let mut f_bytes = Vec::new();
        f_bytes.extend_from_slice(&1.5f32.to_le_bytes());
        f_bytes.extend_from_slice(&(-2.25f32).to_le_bytes());
        let v3 = decode_raw_attr(&f_bytes, 0, 8, 0, 3, 2, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(v3, [1.5, -2.25, 0.0, 1.0]);
    }

    #[test]
    fn dump_and_reload_replacement_obj_roundtrips_registers_and_scales() {
        let dir = std::env::temp_dir().join(format!("zakuro_mesh_mod_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut verts = vec![[[0.0f32; 4]; INPUT_REGISTERS]; 3];
        let pos = [[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [0.0, 100.0, 0.0]];
        let nrm = [[0.0, 0.0, 127.0], [0.0, 0.0, 127.0], [0.0, 0.0, 127.0]];
        let uv = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        let col = [[255.0, 200.0, 150.0, 255.0]; 3];
        for i in 0..3 {
            verts[i][0] = [pos[i][0], pos[i][1], pos[i][2], 1.0];
            verts[i][1] = [nrm[i][0], nrm[i][1], nrm[i][2], 1.0];
            verts[i][2] = [uv[i][0], uv[i][1], 0.0, 1.0];
            verts[i][3] = col[i];
        }
        let indices = [0u32, 1, 2];
        let mut fc = [0u32; INPUT_REGISTERS];
        fc[0] = 3;
        fc[1] = 3;
        fc[2] = 2;
        fc[3] = 4;
        let hash = compute_mesh_hash(0xF, &indices, |i| pos[i], 3);
        write_dumped_mesh(&dir, hash, 0xF, &[0, 1, 2, 3], &verts, &indices, &fc, "test.png", 0xABCD).unwrap();

        let reg = MeshModRegistry::open_many(std::slice::from_ref(&dir)).expect("registry loads");
        assert_eq!(reg.replacement_count(), 1);
        let loaded = reg.get(hash).expect("hash lookup hits");
        assert_eq!(loaded.indices, vec![0, 1, 2]);
        assert_eq!(loaded.vertices.len(), 3);
        assert_eq!(loaded.meta.nrm_reg, Some(1));
        assert!((loaded.meta.nrm_scale - 127.0).abs() < 1e-2);
        assert_eq!(loaded.meta.uv0_reg, Some(2));
        assert_eq!(loaded.meta.color_reg, Some(3));
        assert!((loaded.vertices[1][0][0] - 100.0).abs() < 1e-3);
        assert!((loaded.vertices[1][1][2] - 127.0).abs() < 1e-2);
        assert!((loaded.vertices[2][2][1] - 1.0).abs() < 1e-4);
        assert!((loaded.vertices[0][3][1] - 200.0).abs() < 1e-2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn skinned_bone_registers_roundtrip_via_extra_vr_comments() {
        let dir = std::env::temp_dir().join(format!("zakuro_mesh_mod_skin_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut verts = vec![[[0.0f32; 4]; INPUT_REGISTERS]; 3];
        let pos = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]];
        let bone_idx = [[1.0, 2.0, 0.0, 0.0], [2.0, 3.0, 0.0, 0.0], [1.0, 3.0, 0.0, 0.0]];
        let bone_wt = [[75.0, 25.0, 0.0, 0.0], [60.0, 40.0, 0.0, 0.0], [100.0, 0.0, 0.0, 0.0]];
        for i in 0..3 {
            verts[i][0] = [pos[i][0], pos[i][1], pos[i][2], 1.0];
            verts[i][1] = [0.0, 0.0, 127.0, 1.0];
            verts[i][4] = [0.5, 0.5, 0.0, 1.0];
            verts[i][7] = bone_idx[i];
            verts[i][8] = bone_wt[i];
        }
        let indices = [0u32, 1, 2];
        let mut fc = [0u32; INPUT_REGISTERS];
        fc[0] = 3;
        fc[1] = 3;
        fc[4] = 2;
        fc[7] = 4;
        fc[8] = 4;
        let mask = (1 << 0) | (1 << 1) | (1 << 4) | (1 << 7) | (1 << 8);
        let hash = compute_mesh_hash(mask, &indices, |i| pos[i], 3);
        write_dumped_mesh(&dir, hash, mask, &[0, 1, 4, 7, 8], &verts, &indices, &fc, "pit.png", 0x1234).unwrap();

        let reg = MeshModRegistry::open_many(std::slice::from_ref(&dir)).expect("registry loads");
        let loaded = reg.get(hash).expect("skinned hash lookup hits");
        assert!(loaded.meta.extra_regs.contains(&7) || loaded.meta.color_reg == Some(7));
        assert!(loaded.meta.extra_regs.contains(&8));
        assert!((loaded.vertices[1][7][0] - 2.0).abs() < 1e-3);
        assert!((loaded.vertices[1][8][1] - 40.0).abs() < 1e-3);
        assert!((loaded.vertices[2][8][0] - 100.0).abs() < 1e-3);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
