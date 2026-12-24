//! Unified Kid Icarus: Uprising parchment settings page with smooth page-navigation
//! transitions and category tabs (Graphics, Audio & Window, Controls, Controller, System).

use egui::{pos2, vec2, Align2, Color32, CornerRadius, FontId, Margin, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui};

use crate::gamepad::{button_label, GamepadSnapshot};
use crate::hud_preview::{HudPreviewCache, PreviewAssetKind};
use crate::menus::{
    bind_name, heavy_title, parchment_button, parchment_frame, vine, Action, Menus, SettingsTab,
    CONTROLS_HINT_ENABLED, INK, ORANGE, PAPER, PAPER_LINE, PAPER_SHADOW, RED, SHADOW,
};
use crate::settings::{
    AchievementPopupMode, AndroidOrientation, ButtonLabels, ButtonPromptStyle, CameraPanMode,
    GyroSpace,
    CameraSource, Filter,
    FpsLimit, HudCombatMode, HudCorner, HudPowerLabel, HudPreset, HudSettings, InputAtom, KeyBind,
    Keys, Language, MouseBind, PadButtons, PresetExportScope, Renderer, Screens, SecondaryDisplayMode, Settings,
    SprintMode, Stereo3d, TopShape, TouchOverlayMode, VoiceLanguage, WindowMode,
};

/// Embedded repository `CHANGELOG.md` rendered by the in-app parchment Changelog viewer.
pub const RAW_CHANGELOG_MD: &str = include_str!("../../../../CHANGELOG.md");

/// Parchment inner margin around the unified settings page.
const MARGIN: i8 = 18;
const MUTED_INK: Color32 = Color32::from_rgb(84, 74, 66);
const UV_FULL: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

impl Menus {
    /// Unified Kid Icarus parchment settings page with animated horizontal slide navigation.
    /// Shown whenever `options_open` is true, or in KIU mode whenever `settings_open` is true
    /// (and during the brief slide-out transition after closing).
    pub fn options(
        &mut self,
        ctx: &egui::Context,
        settings: &mut Settings,
        pad_snapshot: Option<&GamepadSnapshot>,
        hud_preview: &mut HudPreviewCache,
    ) -> Vec<Action> {
        let mut actions = Vec::new();
        let eased = self.step_settings_anim(ctx);
        let vis = ((eased - 0.35) / 0.65).clamp(0.0, 1.0);
        if !self.parchment_settings_target() {
            // closing the settings cancels a held HUD edit
            if self.hud_replace_prompt.take().is_some() {
                crate::pad_nav::clear_active_dialog(ctx);
            }
        }
        if vis <= 0.01 {
            if !self.parchment_settings_target() {
                self.hud_editor_open = false;
                self.rebinding = None;
                self.rebind_capture.clear();
                self.rebinding_pad = None;
            }
            return actions;
        }

        let before = settings.clone();
        // Esc / B answers an open HUD prompt with Cancel, before the editor or page below sees it.
        let prompt_escape = self.hud_replace_prompt.is_some()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let screen = ctx.content_rect();
        let outer_pad = 32.0_f32;
        let width = (screen.width() - outer_pad).clamp(320.0, 756.0);
        let max_height = (screen.height() - outer_pad).clamp(240.0, 610.0);
        let slide = (screen.width() * 0.24).clamp(120.0, 300.0);
        let offset_x = slide * (1.0 - eased);
        let frame = parchment_frame(MARGIN, vis);

        let mut close_requested = false;
        let mut open_hud_editor = false;
        let prompt_open = self.hud_replace_prompt.is_some();

        if self.hud_editor_open {
            draw_expanded_hud_editor(
                ctx,
                &mut settings.hud,
                &mut self.hud_combat_mode,
                hud_preview,
                &mut self.hud_editor_open,
                vis,
                !prompt_open,
            );
            if !self.hud_editor_open {
                ctx.request_repaint();
            }
        } else {
        egui::Window::new("Settings")
            .id(egui::Id::new("kiu options"))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .interactable(vis >= 0.95 && !prompt_open)
            .anchor(egui::Align2::CENTER_CENTER, vec2(offset_x, 0.0))
            .frame(frame)
            .min_width(width)
            .max_width(width)
            .max_height(max_height)
            .show(ctx, |ui| {
                crate::pad_nav::begin_settings_nav_frame(ui.ctx(), self.settings_tab.index());
                ui.multiply_opacity(vis);
                paper(ui.visuals_mut());
                ui.set_width(width - 2.0 * MARGIN as f32);

                let (title, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
                heavy_title(ui.painter(), "SETTINGS", title.center().x, title.min.y, 1.0);
                ui.add_space(6.0);

                // Category tab bar (centered row on desktop, wraps cleanly on narrow screens).
                let tabs_top = ui.cursor().min.y;
                self.draw_tab_bar(ui, vis);
                let tabs_h = (ui.cursor().min.y - tabs_top).max(30.0);
                ui.add_space(10.0);

                // Scrollable tab content sized to leave room for header + wrapped tab bar + pinned footer.
                let scroll_max_h = (max_height - 185.0 - tabs_h).max(110.0);
                let scroll_min_h = scroll_max_h.min(340.0);
                let tab_progress = self.tab_anim.clamp(0.0, 1.0);

                let scroll_out = egui::ScrollArea::vertical()
                    .id_salt(("kiu_settings_scroll", self.settings_tab.index()))
                    .min_scrolled_height(scroll_min_h)
                    .max_height(scroll_max_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        crate::pad_nav::set_settings_nav_in_scroll(ui.ctx(), true);
                        let layer_id = ui.layer_id();
                        let start_idx = ui.ctx().graphics_mut(|g| g.entry(layer_id).next_idx());
                        let content_w = (ui.available_width() - 8.0).max(240.0);
                        ui.set_width(content_w);
                        match self.settings_tab {
                            SettingsTab::Graphics => tab_graphics(ui, self, settings, &mut actions),
                            SettingsTab::Hud => tab_hud(
                                ui,
                                self,
                                settings,
                                hud_preview,
                                &mut open_hud_editor,
                                &mut actions,
                            ),
                            SettingsTab::AudioWindow => tab_audio_window(ui, self, settings, &mut actions),
                            SettingsTab::Controls => tab_controls(ui, self, settings, &mut actions),
                            SettingsTab::Controller => tab_controller(ui, self, settings, pad_snapshot, &mut actions),
                            SettingsTab::Mods => tab_mods(ui, self, settings, &mut actions),
                            SettingsTab::System => tab_system(ui, self, settings, &mut actions),
                            SettingsTab::Community => tab_community(ui, &mut actions),
                        }
                        ui.add_space(6.0);
                        Menus::stagger_fly_in_up(ui.ctx(), layer_id, start_idx, tab_progress);
                        crate::pad_nav::set_settings_nav_in_scroll(ui.ctx(), false);
                    });
                crate::pad_nav::record_settings_scroll(
                    ui.ctx(),
                    ui.layer_id(),
                    scroll_out.id,
                    scroll_out.inner_rect,
                    scroll_out.content_size,
                );

                ui.add_space(10.0);
                // Subtle parchment rule above pinned Back bar.
                let (rule_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 2.0), Sense::hover());
                ui.painter().line_segment(
                    [pos2(rule_rect.min.x + 8.0, rule_rect.center().y), pos2(rule_rect.max.x - 8.0, rule_rect.center().y)],
                    Stroke::new(1.0, PAPER_SHADOW),
                );
                ui.add_space(10.0);

                // Pinned bottom Back button, centered.
                let back_w = 148.0_f32;
                let back_lead = ((ui.available_width() - back_w) * 0.5).max(0.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(back_lead);
                    let back_resp = parchment_button(ui, "← Back", vec2(back_w, 32.0), false);
                    crate::pad_nav::record_settings_back(ui.ctx(), back_resp.id);
                    if back_resp.clicked() {
                        close_requested = true;
                    }
                });
                ui.add_space(10.0);

                footer(ui, "Esc / B goes back · L / R switches tabs · X shows a tip · Changes save automatically.", vis);

                // Decorative black vines in the parchment's top corners.
                let edge = ui.min_rect().expand(MARGIN as f32);
                let painter = ui.painter().with_clip_rect(ctx.content_rect());
                vine(&painter, edge.min + vec2(7.0, 7.0), vec2(1.0, 0.0), vec2(0.0, 1.0), 36.0);
                vine(&painter, pos2(edge.max.x - 7.0, edge.min.y + 7.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), 36.0);
            });
            if open_hud_editor {
                self.hud_editor_open = true;
                ctx.request_repaint();
            }
        }

        if close_requested {
            self.options_open = false;
            self.settings_open = false;
            self.hud_editor_open = false;
            self.rebinding = None;
            self.rebind_capture.clear();
            self.rebinding_pad = None;
            if self.hud_replace_prompt.take().is_some() {
                crate::pad_nav::clear_active_dialog(ctx);
            }
        }
        self.hold_hud_edit_replacing_custom(ctx, &before.hud, &mut settings.hud, prompt_escape);
        if *settings != before {
            actions.push(Action::Settings);
        }
        actions
    }

    /// Holds back an edit made on a built-in HUD preset that would replace the profile's saved
    /// Custom layout, and asks first. While the question is open, nothing else changes the HUD.
    fn hold_hud_edit_replacing_custom(
        &mut self,
        ctx: &egui::Context,
        before: &HudSettings,
        hud: &mut HudSettings,
        escape: bool,
    ) {
        if self.hud_replace_prompt.is_none() {
            let modes = hud.replaced_custom_layouts(before);
            if modes.is_empty() {
                return;
            }
            self.hud_replace_prompt = Some(HudReplacePrompt { edited: hud.clone(), modes, focus: 0, focus_placed: false });
        }
        *hud = before.clone();
        let viewed = self.hud_combat_mode;
        let Some(prompt) = self.hud_replace_prompt.as_mut() else { return };
        let choice = if escape {
            crate::pad_nav::clear_active_dialog(ctx);
            Some(HudReplaceChoice::Cancel)
        } else {
            draw_hud_replace_prompt(ctx, prompt, viewed)
        };
        if choice.is_some() {
            ctx.request_repaint();
        }
        match choice {
            None => {}
            Some(HudReplaceChoice::Cancel) => self.hud_replace_prompt = None,
            Some(HudReplaceChoice::Replace) => {
                if let Some(prompt) = self.hud_replace_prompt.take() {
                    *hud = prompt.edited;
                }
            }
            Some(HudReplaceChoice::EditCustom) => {
                if let Some(prompt) = self.hud_replace_prompt.take() {
                    for mode in prompt.modes {
                        hud.apply_preset_for(mode, HudPreset::Custom);
                    }
                }
            }
        }
    }

    fn draw_tab_bar(&mut self, ui: &mut Ui, vis: f32) {
        let gap = 5.0_f32;
        let has_update = self.has_pending_update();
        let widths = [
            72.0_f32,
            46.0,
            112.0,
            128.0,
            82.0,
            52.0,
            if has_update { 74.0 } else { 66.0 },
            86.0,
        ];
        let total_row_w: f32 = widths.iter().sum::<f32>() + gap * (widths.len() as f32 - 1.0);
        let avail = ui.available_width();

        let draw_tab = |ui: &mut Ui, tab: SettingsTab, w: f32, h: f32, active: bool| -> bool {
            let mut resp = crate::menus::parchment_tab_button(ui, tab.label(), vec2(w, h), active);
            crate::pad_nav::record_settings_tab(ui.ctx(), resp.id, active);
            if tab == SettingsTab::System && has_update {
                let badge_pos = pos2(resp.rect.right() - 4.0, resp.rect.top() + 3.0);
                let painter = ui.painter().with_clip_rect(ui.ctx().content_rect());
                crate::menus::paint_warning_icon(&painter, badge_pos, 15.0, vis);
                resp = resp.on_hover_text("Update available — open System to install.");
            } else if tab == SettingsTab::Community {
                let badge_pos = pos2(resp.rect.right() - 3.0, resp.rect.top() + 2.0);
                let painter = ui.painter().with_clip_rect(ui.ctx().content_rect());
                crate::menus::paint_discord_badge(&painter, badge_pos, 20.0, vis);
                resp = resp.on_hover_text("Join the Discord server for release & beta announcements.");
            }
            resp.clicked() && !active
        };

        if avail >= total_row_w {
            let lead = (avail - total_row_w) * 0.5;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(lead);
                for (i, (&tab, &w)) in SettingsTab::ALL.iter().zip(&widths).enumerate() {
                    if i > 0 {
                        ui.add_space(gap);
                    }
                    let active = self.settings_tab == tab;
                    if draw_tab(ui, tab, w, 30.0, active) {
                        self.tab_dir = if tab.index() >= self.settings_tab.index() { 1.0 } else { -1.0 };
                        self.settings_tab = tab;
                        self.tab_anim = 0.0;
                        self.rebinding = None;
                        self.rebind_capture.clear();
                        self.rebinding_pad = None;
                    }
                }
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for (&tab, &w) in SettingsTab::ALL.iter().zip(&widths) {
                    let active = self.settings_tab == tab;
                    let compact_w = w.min(avail * 0.46);
                    if draw_tab(ui, tab, compact_w, 28.0, active) {
                        self.tab_dir = if tab.index() >= self.settings_tab.index() { 1.0 } else { -1.0 };
                        self.settings_tab = tab;
                        self.tab_anim = 0.0;
                        self.rebinding = None;
                        self.rebind_capture.clear();
                        self.rebinding_pad = None;
                    }
                }
            });
        }
    }
}

fn label_col_width(ui: &Ui) -> f32 {
    (ui.available_width() * 0.36).clamp(116.0, 195.0)
}

fn combo_width(ui: &Ui) -> f32 {
    (ui.available_width() - label_col_width(ui) - 24.0).clamp(150.0, 320.0)
}

fn tab_graphics(ui: &mut Ui, menus: &Menus, settings: &mut Settings, actions: &mut Vec<Action>) {
    let col_w = label_col_width(ui);
    let cw = combo_width(ui);

    plate(ui, "RENDERING");
    egui::Grid::new("kiu_gfx_render")
        .num_columns(2)
        .min_col_width(col_w)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            row(
                ui,
                "Backend",
                "Graphics API used to present frames. Vulkan is strongly recommended; OpenGL (Software) is a legacy fallback and is not performant. Takes effect after a restart; the new one must then be kept, or it goes back on its own after 15 seconds.",
                |ui| {
                    #[cfg(target_os = "android")]
                    {
                        settings.renderer = Renderer::Vulkan;
                        ui.label(RichText::new("Vulkan (Android)").strong().color(INK))
                    }
                    #[cfg(not(target_os = "android"))]
                    {
                        let previous = settings.renderer;
                        let response = ui
                            .vertical(|ui| {
                                let combo = ui
                                    .horizontal(|ui| {
                                        let combo = egui::ComboBox::from_id_salt("kiu_renderer")
                                            .width(cw)
                                            .selected_text(settings.renderer.display_name())
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(&mut settings.renderer, Renderer::Vulkan, Renderer::Vulkan.display_name());
                                                ui.selectable_value(&mut settings.renderer, Renderer::OpenGl, Renderer::OpenGl.display_name());
                                            })
                                            .response;
                                        if menus.active_renderer.is_some_and(|active| active != settings.renderer)
                                            && parchment_button(ui, "Restart Now", vec2(120.0, 26.0), true)
                                                .on_hover_text("Restarts with the new backend. You will be asked to keep it.")
                                                .clicked()
                                        {
                                            actions.push(Action::RestartForBackend);
                                        }
                                        combo
                                    })
                                    .inner;
                                if settings.renderer == Renderer::OpenGl {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new("Warning: OpenGL (Software) is a legacy fallback and is not performant for 3D gameplay.")
                                                .small()
                                                .color(Color32::from_rgb(168, 34, 34)),
                                        )
                                        .wrap(),
                                    );
                                }
                                combo
                            })
                            .inner;
                        if settings.renderer != previous {
                            settings.choose_renderer(previous);
                        }
                        response
                    }
                },
            );
            if let Some(compat) = &menus.vulkan_compat {
                let compat_desc = if compat.using_compat_fallback {
                    "Active Vulkan path. Compatibility fallback mode uses Vulkan 1.1/1.2 extensions automatically for older mobile GPUs."
                } else {
                    "Active Vulkan device and API capabilities."
                };
                row(ui, "Vulkan status", compat_desc, |ui| {
                    ui.vertical(|ui| {
                        let gpu_prefix = if menus.gpu_name.is_empty() {
                            String::new()
                        } else {
                            format!("{} · ", menus.gpu_name)
                        };
                        ui.label(RichText::new(format!("{gpu_prefix}{}", compat.summary())).strong().color(INK));
                        if compat.using_compat_fallback {
                            ui.label(
                                RichText::new("Running compatibility fallback (dynamic rendering / sync2 / descriptor pool extensions).")
                                    .small()
                                    .color(MUTED_INK),
                            );
                        }
                    })
                    .response
                });
            }
            #[cfg(target_os = "android")]
            row(
                ui,
                "Custom Vulkan driver",
                "Optional Adreno Turnip driver (.zip or .so) loaded via libvulkan hook. Takes effect on next launch.",
                |ui| {
                    ui.vertical(|ui| {
                        let active_label = settings
                            .android_custom_driver_name
                            .as_deref()
                            .or_else(|| {
                                settings
                                    .android_custom_driver_path
                                    .as_ref()
                                    .and_then(|p| p.file_name())
                                    .and_then(|n| n.to_str())
                            })
                            .unwrap_or("System Vulkan driver");
                        ui.label(RichText::new(active_label).strong().color(INK));
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if parchment_button(ui, "Pick Custom Driver (.zip/.so)...", vec2(210.0, 26.0), false).clicked() {
                                actions.push(Action::PickCustomVulkanDriver);
                            }
                            if settings.android_custom_driver_path.is_some()
                                && parchment_button(ui, "Reset", vec2(74.0, 26.0), false).clicked()
                            {
                                actions.push(Action::ResetCustomVulkanDriver);
                            }
                        });
                    })
                    .response
                },
            );
            row(ui, "Hardware 3D rasterizer", "Draw 3D scenes on your desktop GPU instead of the software rasterizer.", |ui| {
                ui.checkbox(&mut settings.hardware_rasterizer, "")
            });
            let gpu = settings.hardware_rasterizer;
            row(ui, "Internal resolution", "Internal 3D rendering resolution (changes live; up to 16x = 6400x3840). Values above 1x also enable edge-directed upscaling for intro and cutscene FMVs.", |ui| {
                ui.add_enabled(
                    gpu,
                    egui::Slider::new(&mut settings.resolution, 1..=zakuro_gpu::MAX_SCALE).custom_formatter(|v, _| {
                        let s = v.round() as u32;
                        format!("{s}x ({}p)", s * 240)
                    }),
                )
            });
            let af_label = |v: u32| if v <= 1 { "Off".to_owned() } else { format!("{v}x") };
            row(ui, "Anisotropic filtering", "Sharpens 3D textures viewed at shallow angles with negligible cost on desktop GPUs.", |ui| {
                ui.add_enabled_ui(gpu && settings.renderer == Renderer::Vulkan, |ui| {
                    egui::ComboBox::from_id_salt("kiu_af")
                        .width(cw)
                        .selected_text(af_label(settings.anisotropy))
                        .show_ui(ui, |ui| {
                            for level in [1u32, 2, 4, 8, 16] {
                                ui.selectable_value(&mut settings.anisotropy, level, af_label(level));
                            }
                        })
                        .response
                })
                .inner
            });
            row(ui, "FPS limit", "Target frame rate. Game speed & audio stay 1x; above 60 FPS, Frame interpolation renders smooth intermediate 3D frames (disable VSync to exceed monitor Hz).", |ui| {
                egui::ComboBox::from_id_salt("kiu_fps_limit")
                    .width(cw)
                    .selected_text(settings.fps_limit.name())
                    .show_ui(ui, |ui| {
                        for limit in FpsLimit::ALL {
                            ui.selectable_value(&mut settings.fps_limit, limit, limit.name());
                        }
                    })
                    .response
            });
            let can_native_60 = settings.recompiled && settings.fps_limit != FpsLimit::Fps30;
            row(
                ui,
                "Native 60 FPS",
                "Runs Kid Icarus: Uprising's gameplay simulation natively at 60 Hz with 0 frames of interpolation latency (requires Native AOT recompiled code and an FPS limit above 30). Automatically falls back to 30 FPS in Together Mode and during 30 FPS cutscenes/movies. Pairs with Frame interpolation for 90–240/Uncapped FPS.",
                |ui| {
                    ui.add_enabled(can_native_60, egui::Checkbox::new(&mut settings.native_60fps, ""))
                },
            );
            let interpolates = gpu && settings.renderer == Renderer::Vulkan && settings.fps_limit != FpsLimit::Fps30;
            row(
                ui,
                "Frame interpolation",
                "Interpolates 3D motion between rendered frames to match your FPS limit (60, 90, 120, 144, 165, 240, or Uncapped). At 30 FPS base, adds ~1 game frame (~33 ms) of input latency; with Native 60 FPS and an FPS limit above 60, interpolates native 60 Hz frames. Requires GPU + Vulkan.",
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let resp = ui.add_enabled(interpolates, egui::Checkbox::new(&mut settings.frame_interpolation, ""));
                        if settings.native_60fps && settings.fps_limit == FpsLimit::Fps60 {
                            ui.label(
                                RichText::new("Applies to Together Mode (30→60 fallback) or >60 FPS limit")
                                    .small()
                                    .color(MUTED_INK),
                            );
                        }
                        resp
                    })
                    .inner
                },
            );
            row(ui, "VSync", "Syncs frames to display refresh. Disable for lowest mouse-aim latency or uncapped FPS above your monitor's refresh rate.", |ui| {
                ui.checkbox(&mut settings.vsync, "")
            });
            row(ui, "Texture packs", "Load custom HD texture packs (updates live). Manage packs & RomFS mods in Settings -> Mods.", |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.add_enabled(gpu, egui::Checkbox::new(&mut settings.texture_packs, ""));
                    if parchment_button(ui, "Manage Mods →", vec2(132.0, 26.0), false).clicked() {
                        actions.push(Action::OpenModsTab);
                    }
                    if settings.texture_packs && menus.mods.active_texture_count > 0 {
                        ui.label(
                            RichText::new(format!("{} textures", menus.mods.active_texture_count))
                                .small()
                                .color(MUTED_INK),
                        );
                    }
                })
                .response
            });
        });

    ui.add_space(12.0);
    plate(ui, "LIGHTING & POST-PROCESSING");
    let post_fx_ready = settings.hardware_rasterizer && settings.renderer == Renderer::Vulkan;
    egui::Grid::new("kiu_gfx_post_fx")
        .num_columns(2)
        .min_col_width(col_w)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            let pfx_before = settings.post_fx;
            row(
                ui,
                "Visual preset",
                "One-click lighting & depth-of-field profile (updates live). Applies only to 3D worlds; 2D HUD, crosshairs, subtitles, and menus always remain 100% sharp.",
                |ui| {
                    ui.add_enabled_ui(post_fx_ready, |ui| {
                        let mut chosen = settings.post_fx.preset;
                        let resp = egui::ComboBox::from_id_salt("kiu_postfx_preset")
                            .width(cw)
                            .selected_text(chosen.name())
                            .show_ui(ui, |ui| {
                                for preset in zakuro_gpu::PostFxPreset::ALL {
                                    ui.selectable_value(&mut chosen, preset, preset.name());
                                }
                            })
                            .response;
                        if chosen != settings.post_fx.preset {
                            if chosen == zakuro_gpu::PostFxPreset::Custom {
                                settings.post_fx.preset = zakuro_gpu::PostFxPreset::Custom;
                            } else {
                                settings.post_fx = zakuro_gpu::PostFxConfig::from_preset(chosen);
                            }
                        }
                        resp
                    })
                    .inner
                },
            );
            row(
                ui,
                "Ambient occlusion (GTAO)",
                "Screen-space horizon contact shadows with colored multi-bounce light. Grounds Pit, statues, and temple crevices without making bright colors muddy.",
                |ui| {
                    ui.add_enabled_ui(post_fx_ready, |ui| {
                        ui.horizontal(|ui| {
                            let cb = ui.checkbox(&mut settings.post_fx.gtao_enabled, "");
                            let sl = ui.add_enabled(
                                settings.post_fx.gtao_enabled,
                                egui::Slider::new(&mut settings.post_fx.gtao_strength, 0.0..=1.5)
                                    .step_by(0.05)
                                    .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                            );
                            cb.union(sl)
                        })
                        .inner
                    })
                    .inner
                },
            );
            row(
                ui,
                "Dynamic sun shadows",
                "Real-time directional shadows cast along each chapter's live sun vector: Contact Shadows (Fast) traces fine 3D view-space occlusion; 3D Shadow Map + Contact (AAA) adds a 2048x2048 PCF soft shadow map using KIU's own skinned character & building geometry.",
                |ui| {
                    ui.add_enabled_ui(post_fx_ready, |ui| {
                        egui::ComboBox::from_id_salt("kiu_postfx_shadow_mode")
                            .width(cw)
                            .selected_text(settings.post_fx.shadow_mode.name())
                            .show_ui(ui, |ui| {
                                for mode in zakuro_gpu::ShadowMode::ALL {
                                    ui.selectable_value(&mut settings.post_fx.shadow_mode, mode, mode.name());
                                }
                            })
                            .response
                    })
                    .inner
                },
            );
            row(
                ui,
                "Shadow intensity",
                "Controls how rich and grounded cast sun shadows look (0%-150%), tinted naturally by each chapter's live sky bounce color.",
                |ui| {
                    ui.add_enabled(
                        post_fx_ready && settings.post_fx.shadow_mode != zakuro_gpu::ShadowMode::Off,
                        egui::Slider::new(&mut settings.post_fx.shadow_strength, 0.0..=1.5)
                            .step_by(0.05)
                            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                    )
                },
            );
            row(
                ui,
                "Shadow softness",
                "Controls PCF penumbra filter radius for the 2048x2048 3D shadow map (25%-200%). Lower values give crisp noon shadows; higher values create soft dreamy edges.",
                |ui| {
                    ui.add_enabled(
                        post_fx_ready && settings.post_fx.shadow_mode == zakuro_gpu::ShadowMode::Full3d,
                        egui::Slider::new(&mut settings.post_fx.shadow_softness, 0.25..=2.0)
                            .step_by(0.05)
                            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                    )
                },
            );
            row(
                ui,
                "Smooth 3D tessellation",
                "Hardware Vulkan Phong Tessellation smoothly curves low-poly 3DS silhouettes (Pit, weapons, bosses, arches & columns) using per-vertex tangent planes with crease protection.",
                |ui| {
                    ui.add_enabled_ui(post_fx_ready, |ui| {
                        egui::ComboBox::from_id_salt("kiu_postfx_tess_mode")
                            .width(cw)
                            .selected_text(settings.post_fx.tess_mode.name())
                            .show_ui(ui, |ui| {
                                for mode in zakuro_gpu::MeshTessMode::ALL {
                                    ui.selectable_value(&mut settings.post_fx.tess_mode, mode, mode.name());
                                }
                            })
                            .response
                    })
                    .inner
                },
            );
            row(
                ui,
                "PBR materials (GGX & IBL)",
                "Real-time physically based shading (GGX metallic/roughness specular, Fresnel, sky/hall environment reflections) with automatic support for companion Ubisoft CHORD `_nrm`/`_orm`/`_emi` maps.",
                |ui| {
                    ui.add_enabled_ui(post_fx_ready, |ui| {
                        ui.horizontal(|ui| {
                            let cb = ui.checkbox(&mut settings.post_fx.pbr_enabled, "");
                            let sl = ui.add_enabled(
                                settings.post_fx.pbr_enabled,
                                egui::Slider::new(&mut settings.post_fx.pbr_strength, 0.0..=1.5)
                                    .step_by(0.05)
                                    .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                            );
                            cb.union(sl)
                        })
                        .inner
                    })
                    .inner
                },
            );
            row(
                ui,
                "Surface normal relief",
                "Controls micro-normal & companion `_nrm.png` bump depth for stone brickwork, wood grain, feathers, and engraved armor (0%-150%).",
                |ui| {
                    ui.add_enabled(
                        post_fx_ready && settings.post_fx.pbr_enabled,
                        egui::Slider::new(&mut settings.post_fx.pbr_bump_strength, 0.0..=1.5)
                            .step_by(0.05)
                            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                    )
                },
            );
            row(
                ui,
                "Parallax depth (POM)",
                "6-step Parallax Occlusion Mapping gives flat castle walls and stone tiles true 3D surface depth without distorting geometry seams (0%-150%).",
                |ui| {
                    ui.add_enabled(
                        post_fx_ready && settings.post_fx.pbr_enabled,
                        egui::Slider::new(&mut settings.post_fx.pbr_pom_strength, 0.0..=1.5)
                            .step_by(0.05)
                            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                    )
                },
            );
            row(
                ui,
                "Indirect light bounce (SSGI)",
                "Half-resolution screen-space global illumination lets glowing streetlamps, lava, stained stone, and sunlit surfaces cast soft colored bounce light onto nearby walls and Pit.",
                |ui| {
                    ui.add_enabled_ui(post_fx_ready, |ui| {
                        ui.horizontal(|ui| {
                            let cb = ui.checkbox(&mut settings.post_fx.ssgi_enabled, "");
                            let sl = ui.add_enabled(
                                settings.post_fx.ssgi_enabled,
                                egui::Slider::new(&mut settings.post_fx.ssgi_strength, 0.0..=1.5)
                                    .step_by(0.05)
                                    .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                            );
                            cb.union(sl)
                        })
                        .inner
                    })
                    .inner
                },
            );
            row(
                ui,
                "Soft HDR bloom",
                "5-level Karis-filtered soft glow for sunbeams, sacred treasures, glowing weapon shots, and magic explosions without harsh 1-pixel flicker.",
                |ui| {
                    ui.add_enabled_ui(post_fx_ready, |ui| {
                        ui.horizontal(|ui| {
                            let cb = ui.checkbox(&mut settings.post_fx.bloom_enabled, "");
                            let sl = ui.add_enabled(
                                settings.post_fx.bloom_enabled,
                                egui::Slider::new(&mut settings.post_fx.bloom_strength, 0.0..=1.5)
                                    .step_by(0.05)
                                    .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                            );
                            cb.union(sl)
                        })
                        .inner
                    })
                    .inner
                },
            );
            row(
                ui,
                "Tone mapping",
                "Linear-space filmic highlight rolloff. AgX Crisp keeps bright skies and golden colors lush and airy (Nintendo remaster style); ACES Filmic adds deeper cinematic contrast.",
                |ui| {
                    ui.add_enabled_ui(post_fx_ready, |ui| {
                        egui::ComboBox::from_id_salt("kiu_postfx_tonemap")
                            .width(cw)
                            .selected_text(settings.post_fx.tonemap.name())
                            .show_ui(ui, |ui| {
                                for mode in zakuro_gpu::ToneMapMode::ALL {
                                    ui.selectable_value(&mut settings.post_fx.tonemap, mode, mode.name());
                                }
                            })
                            .response
                    })
                    .inner
                },
            );
            row(
                ui,
                "Color vibrance",
                "Perceptual color richness adjustment (-30% to +50%) that gently enlivens muted textures without oversaturating bright skies or skin tones.",
                |ui| {
                    ui.add_enabled(
                        post_fx_ready,
                        egui::Slider::new(&mut settings.post_fx.vibrance, -0.30..=0.50)
                            .step_by(0.02)
                            .custom_formatter(|v, _| {
                                let pct = (v * 100.0).round();
                                if pct.abs() < 0.5 {
                                    "0% (Neutral)".to_owned()
                                } else if pct > 0.0 {
                                    format!("+{pct:.0}%")
                                } else {
                                    format!("{pct:.0}%")
                                }
                            }),
                    )
                },
            );
            row(
                ui,
                "Atmosphere & rim light",
                "Live sky-tinted distance aerial haze for grand scale plus a subtle sunlit depth-edge sheen on foreground characters and weapons.",
                |ui| {
                    ui.add_enabled_ui(post_fx_ready, |ui| {
                        ui.horizontal(|ui| {
                            let cb = ui.checkbox(&mut settings.post_fx.atmosphere_enabled, "");
                            let sl = ui.add_enabled(
                                settings.post_fx.atmosphere_enabled,
                                egui::Slider::new(&mut settings.post_fx.atmosphere_strength, 0.0..=1.5)
                                    .step_by(0.05)
                                    .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                            );
                            cb.union(sl)
                        })
                        .inner
                    })
                    .inner
                },
            );
            row(
                ui,
                "Dynamic depth of field",
                "Scene-aware circular bokeh DoF: Air Battles soften only the far horizon (Pit & enemies stay razor-sharp); Land Battles protect Pit and smoothly pull focus on Z-Target; Cutscenes, Solo Hub & Idol/Weapon viewers use rich cinematic bokeh.",
                |ui| {
                    ui.add_enabled_ui(post_fx_ready, |ui| {
                        egui::ComboBox::from_id_salt("kiu_postfx_dof_mode")
                            .width(cw)
                            .selected_text(settings.post_fx.dof_mode.name())
                            .show_ui(ui, |ui| {
                                for mode in zakuro_gpu::DofMode::ALL {
                                    ui.selectable_value(&mut settings.post_fx.dof_mode, mode, mode.name());
                                }
                            })
                            .response
                    })
                    .inner
                },
            );
            row(
                ui,
                "DoF bokeh strength",
                "Controls blur disc intensity when Dynamic Depth of Field is enabled (0%-150%).",
                |ui| {
                    ui.add_enabled(
                        post_fx_ready && settings.post_fx.dof_mode != zakuro_gpu::DofMode::Off,
                        egui::Slider::new(&mut settings.post_fx.dof_strength, 0.0..=1.5)
                            .step_by(0.05)
                            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                    )
                },
            );
            // If user tweaked any individual lighting/DoF control, keep preset badge synced automatically.
            if settings.post_fx != pfx_before && settings.post_fx.preset == pfx_before.preset {
                settings.post_fx.sync_preset_label();
            }
        });
    ui.add_space(4.0);
    ui.label(
        RichText::new(if post_fx_ready {
            "All lighting & DoF controls update live on the 3D scene only — HUD, reticles, subtitles, and menus stay 100% sharp."
        } else {
            "Requires Vulkan backend + Hardware 3D rasterizer."
        })
        .small()
        .color(MUTED_INK),
    );

    ui.add_space(12.0);
    plate(ui, "DISPLAY");
    egui::Grid::new("kiu_gfx_display")
        .num_columns(2)
        .min_col_width(col_w)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            if !cfg!(target_os = "android") {
                row(ui, "Window mode", "Windowed, Windowed Borderless (instant Alt+Tab), or Fullscreen. Press F11 or Alt+Enter anytime to toggle.", |ui| {
                    egui::ComboBox::from_id_salt("kiu_window_mode")
                        .width(cw)
                        .selected_text(settings.window_mode.name())
                        .show_ui(ui, |ui| {
                            for mode in WindowMode::ALL {
                                if ui.selectable_value(&mut settings.window_mode, mode, mode.name()).clicked() {
                                    settings.fullscreen = mode.is_fullscreen_like();
                                }
                            }
                        })
                        .response
                });
            }
            row(ui, "Aspect ratio", "Native 3D widescreen projection with crisp unstretched HUD, reticles, and portraits. Updates live without restarting.", |ui| {
                egui::ComboBox::from_id_salt("kiu_top_shape")
                    .width(cw)
                    .selected_text(settings.top_shape.name())
                    .show_ui(ui, |ui| {
                        for shape in TopShape::ALL {
                            ui.selectable_value(&mut settings.top_shape, shape, shape.name());
                        }
                    })
                    .response
            });
            row(
                ui,
                "Land FOV",
                "Adjusts Field of View in Land Battles (-10° to +30° around KIU's ~45° walk / 60° sprint FOV). Staff sniper scope zoom, Air Battles, and cutscenes are unaffected.",
                |ui| {
                    ui.add(
                        egui::Slider::new(
                            &mut settings.land_fov_offset,
                            kiu_common::LAND_FOV_OFFSET_MIN_DEG..=kiu_common::LAND_FOV_OFFSET_MAX_DEG,
                        )
                        .step_by(1.0)
                        .custom_formatter(|v, _| {
                            let rounded = v.round();
                            let approx = 45.0 + rounded;
                            if rounded.abs() < 0.5 {
                                "Default (45°)".to_owned()
                            } else if rounded >= f64::from(kiu_common::LAND_FOV_OFFSET_MAX_DEG) - 0.5 {
                                format!("{approx:.0}° (Quake Pro)")
                            } else if rounded > 0.0 {
                                format!("+{rounded:.0}° ({approx:.0}°)")
                            } else {
                                format!("{rounded:.0}° ({approx:.0}°)")
                            }
                        }),
                    )
                },
            );
            row(
                ui,
                "Air FOV",
                "Adjusts Field of View in Air Battles and Orbit Bosses (-10° to +30° around KIU's native rail camera FOV). Land Battles, menus, and cutscenes are unaffected.",
                |ui| {
                    ui.add(
                        egui::Slider::new(
                            &mut settings.air_fov_offset,
                            kiu_common::AIR_FOV_OFFSET_MIN_DEG..=kiu_common::AIR_FOV_OFFSET_MAX_DEG,
                        )
                        .step_by(1.0)
                        .custom_formatter(|v, _| {
                            let rounded = v.round();
                            let approx = 45.0 + rounded;
                            if rounded.abs() < 0.5 {
                                "Default (0°)".to_owned()
                            } else if rounded >= f64::from(kiu_common::AIR_FOV_OFFSET_MAX_DEG) - 0.5 {
                                format!("+{rounded:.0}° ({approx:.0}° Max)")
                            } else if rounded > 0.0 {
                                format!("+{rounded:.0}° ({approx:.0}°)")
                            } else {
                                format!("{rounded:.0}° ({approx:.0}°)")
                            }
                        }),
                    )
                },
            );
            row(
                ui,
                "Land camera zoom",
                "Pulls the camera farther behind Pit or zooms closer during Land Battles (75%-175%). Preserves wall/ceiling collision and sniper zoom. Hold Ctrl + Scroll Wheel in battle to adjust live.",
                |ui| {
                    ui.add(
                        egui::Slider::new(
                            &mut settings.land_camera_distance,
                            kiu_common::LAND_CAMERA_DISTANCE_MIN..=kiu_common::LAND_CAMERA_DISTANCE_MAX,
                        )
                        .step_by(0.05)
                        .custom_formatter(|v, _| {
                            let pct = (v * 100.0).round();
                            if (pct - 100.0).abs() < 1.0 {
                                "100% (Default)".to_owned()
                            } else {
                                format!("{pct:.0}%")
                            }
                        }),
                    )
                },
            );
            row(ui, "HUD scale", "Scales health bar, score, powers, and pickup cards in battle (50%-150%).", |ui| {
                ui.add(
                    egui::Slider::new(&mut settings.hud.hud_scale, HudSettings::HUD_SCALE_MIN..=HudSettings::HUD_SCALE_MAX)
                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                )
            });
            row(
                ui,
                "Screen layout",
                if cfg!(target_os = "android") {
                    "How the dual 3DS screens are arranged. Pick 'Top over bottom (Stacked)' for stacked dual-screen/portrait play, or 'Automatic 16:9 single-screen (KIU)' for widescreen."
                } else if cfg!(any(debug_assertions, feature = "dev-tools")) {
                    "How the dual screens are arranged. Press F9 while playing to cycle, F10 to swap."
                } else {
                    "How the dual 3DS screens are arranged."
                },
                |ui| {
                    egui::ComboBox::from_id_salt("kiu_screens")
                        .width(cw)
                        .selected_text(settings.layout.name())
                        .show_ui(ui, |ui| {
                            for layout in Screens::ALL {
                                ui.selectable_value(&mut settings.layout, layout, layout.name());
                            }
                        })
                        .response
                },
            );
            if cfg!(target_os = "android") {
                row(
                    ui,
                    "Screen orientation",
                    "Controls portrait vs landscape rotation. 'Auto (follows layout)' unlocks portrait rotation when Screen layout is set to Top over bottom (Stacked).",
                    |ui| {
                        egui::ComboBox::from_id_salt("kiu_android_orientation")
                            .width(cw)
                            .selected_text(settings.android_orientation.name())
                            .show_ui(ui, |ui| {
                                for orient in AndroidOrientation::ALL {
                                    ui.selectable_value(&mut settings.android_orientation, orient, orient.name());
                                }
                            })
                            .response
                    },
                );
                let sec_info = crate::android_bridge::secondary_display_info();
                if sec_info.is_some() || settings.android_secondary_display != SecondaryDisplayMode::Off {
                    row(
                        ui,
                        "Display mode",
                        "Choose between 16:9 Single Screen mode or native Dual Screen mode on dual-screen Android devices (AYN Thor, Ayaneo Pocket DS, Retroid Dual Screen, LG Dual Screen, or USB-C/HDMI).",
                        |ui| {
                            ui.vertical(|ui| {
                                egui::ComboBox::from_id_salt("kiu_android_secondary_display")
                                    .width(cw)
                                    .selected_text(settings.android_secondary_display.name())
                                    .show_ui(ui, |ui| {
                                        for mode in SecondaryDisplayMode::ALL {
                                            ui.selectable_value(&mut settings.android_secondary_display, mode, mode.name());
                                        }
                                    });
                                let status = match sec_info {
                                    Some((w, h)) => format!("2nd display connected ({w}×{h})"),
                                    None => "2nd display disconnected (using Single Screen)".to_owned(),
                                };
                                let color = if sec_info.is_some() {
                                    Color32::from_rgb(36, 118, 56)
                                } else {
                                    MUTED_INK
                                };
                                ui.label(RichText::new(status).small().color(color));
                            })
                            .response
                        },
                    );
                }
            }
            row(ui, "Upscaling filter", "How screen pixels are filtered when scaled to your window.", |ui| {
                egui::ComboBox::from_id_salt("kiu_filter")
                    .width(cw)
                    .selected_text(settings.filter.name())
                    .show_ui(ui, |ui| {
                        for filter in Filter::ALL {
                            ui.selectable_value(&mut settings.filter, filter, filter.name());
                        }
                    })
                    .response
            });
            if !cfg!(target_os = "android") {
                row(ui, "Window scale", "Default window size multiplier.", |ui| {
                    ui.add(egui::Slider::new(&mut settings.scale, 1..=9))
                });
            }
            row(ui, "Whole pixels only", "Scale by integer multiples only, adding clean borders when needed.", |ui| {
                ui.checkbox(&mut settings.integer_scale, "")
            });
        });

    ui.add_space(12.0);
    plate(ui, "STEREOSCOPIC 3D");
    egui::Grid::new("kiu_gfx_3d")
        .num_columns(2)
        .min_col_width(col_w)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            row(ui, "3D mode", "Stereoscopic 3D output mode for glasses, 3D displays, or headsets.", |ui| {
                egui::ComboBox::from_id_salt("kiu_3d")
                    .width(cw)
                    .selected_text(settings.stereo.name())
                    .show_ui(ui, |ui| {
                        for stereo in Stereo3d::ALL {
                            ui.selectable_value(&mut settings.stereo, stereo, stereo.name());
                        }
                    })
                    .response
            });
            let stereo = settings.stereo != Stereo3d::Off;
            row(ui, "3D depth", "Stereoscopic depth slider intensity.", |ui| {
                ui.add_enabled(stereo, egui::Slider::new(&mut settings.depth_3d, 0..=100).suffix("%"))
            });
            row(ui, "Swap eyes", "Swap left and right eye views.", |ui| {
                ui.add_enabled(stereo, egui::Checkbox::without_text(&mut settings.swap_eyes))
            });
        });

    ui.add_space(6.0);
    ui.label(
        RichText::new(if cfg!(any(debug_assertions, feature = "dev-tools")) {
            "F9 cycles layouts in-game, F10 swaps single-screen view. Backend changes apply on next launch."
        } else {
            "Backend changes apply on next launch."
        })
        .small()
        .color(MUTED_INK),
    );
}

struct HudPreviewCanvas {
    rect: Rect,
}

impl HudPreviewCanvas {
    fn pt(&self, x: f32, y: f32) -> Pos2 {
        pos2(
            self.rect.min.x + (x / 400.0) * self.rect.width(),
            self.rect.min.y + (y / 240.0) * self.rect.height(),
        )
    }

    fn box_rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_max(self.pt(x, y), self.pt(x + w, y + h))
    }

    fn u(&self, px: f32) -> f32 {
        (px / 240.0) * self.rect.height()
    }
}

fn rgba_mul(r: u8, g: u8, b: u8, base_a: u8, mul: f32) -> Color32 {
    let a = ((base_a as f32) * mul.clamp(0.0, 1.0)).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

fn white_alpha(mul: f32) -> Color32 {
    let a = (255.0 * mul.clamp(0.0, 1.0)).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(255, 255, 255, a)
}

/// Snapshot of uploaded `egui` texture IDs + native dimensions for all 10 real HUD assets.
struct ResolvedHudTextures {
    is_rom_extracted: bool,
    backdrop: Option<(egui::TextureId, [usize; 2])>,
    health: Option<(egui::TextureId, [usize; 2])>,
    score: Option<(egui::TextureId, [usize; 2])>,
    counters: Option<(egui::TextureId, [usize; 2])>,
    powers: Option<(egui::TextureId, [usize; 2])>,
    air_orbs: Option<(egui::TextureId, [usize; 2])>,
    buffs: Option<(egui::TextureId, [usize; 2])>,
    item_card: Option<(egui::TextureId, [usize; 2])>,
    portrait_left: Option<(egui::TextureId, [usize; 2])>,
    portrait_right: Option<(egui::TextureId, [usize; 2])>,
}

impl ResolvedHudTextures {
    fn resolve(ctx: &egui::Context, cache: &mut HudPreviewCache) -> Self {
        let is_rom_extracted = cache.is_rom_extracted();
        let mut get = |kind: PreviewAssetKind| cache.texture(ctx, kind).map(|t| (t.id(), t.size()));
        Self {
            is_rom_extracted,
            backdrop: get(PreviewAssetKind::Backdrop),
            health: get(PreviewAssetKind::Health),
            score: get(PreviewAssetKind::Score),
            counters: get(PreviewAssetKind::Counters),
            powers: get(PreviewAssetKind::Powers),
            air_orbs: get(PreviewAssetKind::AirOrbs),
            buffs: get(PreviewAssetKind::Buffs),
            item_card: get(PreviewAssetKind::ItemCard),
            portrait_left: get(PreviewAssetKind::PortraitLeft),
            portrait_right: get(PreviewAssetKind::PortraitRight),
        }
    }
}

/// Read-only snapshot of either the Ground Combat or Air Combat HUD profile for
/// layout math and 16:9 canvas rendering.
#[derive(Clone, Copy)]
struct HudProfileView {
    preset: HudPreset,
    show_portraits: bool,
    show_subtitles: bool,
    show_counters: bool,
    show_powers: bool,
    show_buffs: bool,
    show_item_cards: bool,
    item_card_condensed: bool,
    show_health: bool,
    show_score: bool,
    power_label: HudPowerLabel,
    portrait_scale: f32,
    subtitle_scale: f32,
    subtitle_offset: [f32; 2],
    subtitle_color: [u8; 3],
    power_label_offset: [f32; 2],
    power_label_color: [u8; 3],
    hud_scale: f32,
    hud_opacity: f32,
    health_scale: f32,
    score_scale: f32,
    powers_scale: f32,
    counters_opacity: f32,
    powers_opacity: f32,
    buffs_opacity: f32,
    item_card_opacity: f32,
}

impl HudProfileView {
    fn from(hud: &HudSettings, mode: HudCombatMode) -> Self {
        match mode {
            HudCombatMode::Ground => Self {
                preset: hud.preset,
                show_portraits: hud.show_portraits,
                show_subtitles: hud.show_subtitles,
                show_counters: hud.show_counters,
                show_powers: hud.show_powers,
                show_buffs: hud.show_buffs,
                show_item_cards: hud.show_item_cards,
                item_card_condensed: hud.item_card_condensed,
                show_health: hud.show_health,
                show_score: hud.show_score,
                power_label: hud.power_label,
                portrait_scale: hud.portrait_scale,
                subtitle_scale: hud.subtitle_scale,
                subtitle_offset: hud.subtitle_offset,
                subtitle_color: hud.subtitle_color,
                power_label_offset: hud.power_label_offset,
                power_label_color: hud.power_label_color,
                hud_scale: hud.hud_scale,
                hud_opacity: hud.hud_opacity,
                health_scale: hud.health_scale,
                score_scale: hud.score_scale,
                powers_scale: hud.powers_scale,
                counters_opacity: hud.counters_opacity,
                powers_opacity: hud.powers_opacity,
                buffs_opacity: hud.buffs_opacity,
                item_card_opacity: hud.item_card_opacity,
            },
            HudCombatMode::Air => Self {
                preset: hud.air.preset,
                show_portraits: hud.air.show_portraits,
                show_subtitles: hud.air.show_subtitles,
                show_counters: hud.air.show_counters,
                show_powers: hud.air.show_powers,
                show_buffs: false,
                show_item_cards: hud.air.show_item_cards,
                item_card_condensed: hud.air.item_card_condensed,
                show_health: hud.air.show_health,
                show_score: hud.air.show_score,
                power_label: HudPowerLabel::Off,
                portrait_scale: hud.air.portrait_scale,
                subtitle_scale: hud.air.subtitle_scale,
                subtitle_offset: hud.air.subtitle_offset,
                subtitle_color: hud.air.subtitle_color,
                power_label_offset: zakuro_gpu::hud::DEFAULT_POWER_LABEL_OFFSET,
                power_label_color: hud.power_label_color,
                hud_scale: hud.air.hud_scale,
                hud_opacity: hud.air.hud_opacity,
                health_scale: hud.air.health_scale,
                score_scale: hud.air.score_scale,
                powers_scale: hud.air.powers_scale,
                counters_opacity: hud.air.counters_opacity,
                powers_opacity: hud.air.powers_opacity,
                buffs_opacity: 1.0,
                item_card_opacity: hud.air.item_card_opacity,
            },
        }
    }
}

/// Exact 16:9 horizontal aspect-compensation factor (`(5/3) / (16/9) = 15/16 = 0.9375`),
/// matching `zakuro_gpu::widescreen_scale_x()` during 16:9 gameplay and matching the
/// 16:9 HUD Designer preview canvas so element widths and positions match in-game 1:1.
const PREVIEW_SCALE_X: f32 = 15.0 / 16.0;

fn clamp_island_pos(pos: [f32; 2], size: [f32; 2], min_y: f32) -> [f32; 2] {
    let [w, h] = size;
    [
        pos[0].clamp(0.0, (400.0 - w).max(0.0)),
        pos[1].clamp(min_y, (240.0 - h).max(min_y)),
    ]
}

/// Computes the 400×240 bounding boxes `[x, y, w, h]` of every HUD element for both the
/// inline preview and the expanded drag-and-drop editor using the EXACT shared placement
/// solver from `zakuro_gpu::hud` so Designer == In-Game 1:1 across every scale & anchor.
struct HudPreviewLayout {
    portrait_left: [f32; 4],
    portrait_right: [f32; 4],
    subtitles: [f32; 4],
    subtitles_eff_scale: f32,
    power_label: [f32; 4],
    power_label_eff_scale: f32,
    health: [f32; 4],
    score: [f32; 4],
    counters: [f32; 4],
    buffs: [f32; 4],
    item_card: [f32; 4],
    powers: [f32; 4],
    powers_tray_y: f32,
    powers_tray_w: f32,
    powers_tray_h: f32,
    powers_bubble_h: f32,
    powers_above_bar: bool,
}

impl HudPreviewLayout {
    fn compute(hud: &HudSettings, mode: HudCombatMode, tex: &ResolvedHudTextures) -> Self {
        let p = HudProfileView::from(hud, mode);
        let gpu_cfg = hud.to_gpu_config(mode);
        let sx = PREVIEW_SCALE_X;
        let master = p.hud_scale.clamp(HudSettings::HUD_SCALE_MIN, HudSettings::HUD_SCALE_MAX);
        let p_scale = p.portrait_scale.clamp(HudSettings::PORTRAIT_SCALE_MIN, HudSettings::PORTRAIT_SCALE_MAX);
        let health_s = (master * p.health_scale).clamp(0.40, 2.0);
        let score_s = (master * p.score_scale).clamp(0.40, 2.0);

        let pw = (64.0 * p_scale * sx).min(126.0);
        let ph = (78.0 * p_scale).min(152.0);
        let portrait_left = [0.0, 240.0 - ph, pw, ph];
        let portrait_right = [400.0 - pw, 240.0 - ph, pw, ph];

        // Health scales around (0.0, 0.0) identically to `transform_top_battle_hud_triangles` in raster.rs.
        let health = if tex.health.is_some() {
            let hw = (148.0 * health_s * sx).min(260.0);
            let hh = (30.5 * health_s).min(76.0);
            [2.0 * health_s * sx, 3.0 * health_s, hw, hh]
        } else {
            let hw = (142.0 * health_s * sx).min(250.0);
            let hh = (22.0 * health_s).min(56.0);
            [4.0 * health_s * sx, 4.0 * health_s, hw, hh]
        };
        // Score scales around (400.0, 0.0) identically to `transform_top_battle_hud_triangles` in raster.rs.
        let score = if tex.score.is_some() {
            let sw = (94.0 * score_s * sx).min(188.0);
            let sh = (35.0 * score_s).min(74.0);
            [(400.0 - sw).max(0.0), 0.0, sw, sh]
        } else {
            let sw = (88.0 * score_s * sx).min(176.0);
            let sh = (18.0 * score_s).min(46.0);
            [(400.0 - sw - 6.0 * score_s * sx).max(0.0), 6.0 * score_s, sw, sh]
        };

        let (_, counters) =
            zakuro_gpu::hud::resolve_island_for_config(zakuro_gpu::hud::HudIslandKind::Counters, &gpu_cfg, sx);
        let (_, buffs) =
            zakuro_gpu::hud::resolve_island_for_config(zakuro_gpu::hud::HudIslandKind::Buffs, &gpu_cfg, sx);
        let (_, item_card) =
            zakuro_gpu::hud::resolve_island_for_config(zakuro_gpu::hud::HudIslandKind::ItemCard, &gpu_cfg, sx);
        let (_, powers) =
            zakuro_gpu::hud::resolve_island_for_config(zakuro_gpu::hud::HudIslandKind::Powers, &gpu_cfg, sx);
        let (subtitles_eff_scale, subtitles) =
            zakuro_gpu::hud::resolve_subtitle_rect(p.subtitle_scale, p.subtitle_offset, sx);
        let (power_label_eff_scale, mut power_label) = zakuro_gpu::hud::resolve_power_label_rect(
            p.hud_scale,
            p.powers_scale,
            p.power_label_offset,
            sx,
        );
        if p.power_label_offset[0].abs() < 0.5
            && p.power_label_offset[1].abs() < 0.5
            && p.show_subtitles
            && subtitles[1] > 140.0
        {
            // Match in-game `flush_portraits` automatic lift above subtitles when using the default position.
            let lifted_center_y = (subtitles[1] - 11.0).clamp(40.0, 214.0);
            power_label[1] = (lifted_center_y - power_label[3] * 0.5).clamp(0.0, (240.0 - power_label[3]).max(0.0));
        }

        let powers_above_bar = mode == HudCombatMode::Ground && p.power_label == HudPowerLabel::AboveBar;
        let (powers_tray_y, powers_tray_w, powers_tray_h, powers_bubble_h) = if powers_above_bar {
            // Matches `POWERS_ABOVE_BAR_ISLAND`: bubble occupies top 45/88, tray occupies bottom 40/88
            // and spans 136/215 of total island width.
            let bubble_h = powers[3] * (45.0 / 88.0);
            let tray_h = powers[3] * (40.0 / 88.0);
            let tray_w = powers[2] * (136.0 / 215.0);
            (powers[1] + powers[3] - tray_h, tray_w, tray_h, bubble_h)
        } else {
            (powers[1], powers[2], powers[3], 0.0)
        };

        Self {
            portrait_left,
            portrait_right,
            subtitles,
            subtitles_eff_scale,
            power_label,
            power_label_eff_scale,
            health,
            score,
            counters,
            buffs,
            item_card,
            powers,
            powers_tray_y,
            powers_tray_w,
            powers_tray_h,
            powers_bubble_h,
            powers_above_bar,
        }
    }
}

/// Fits a real captured texture into `slot` while strictly preserving its native aspect
/// ratio so partial or differently proportioned sprites are never stretched.
fn fit_tex_in_rect(slot: Rect, tex_px: [usize; 2], align_x: f32, align_y: f32) -> Rect {
    let (tx, ty) = (tex_px[0] as f32, tex_px[1] as f32);
    if tx <= 0.0 || ty <= 0.0 || slot.width() <= 0.0 || slot.height() <= 0.0 {
        return slot;
    }
    let scale = (slot.width() / tx).min(slot.height() / ty);
    let w = tx * scale;
    let h = ty * scale;
    let x = slot.min.x + (slot.width() - w) * align_x.clamp(0.0, 1.0);
    let y = slot.min.y + (slot.height() - h) * align_y.clamp(0.0, 1.0);
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

/// Renders a luminous Air Battle sky & clouds backdrop so Air Combat is immediately
/// distinct from Ground Combat without redundant overlays.
fn paint_air_battle_backdrop(
    painter: &egui::Painter,
    c: &HudPreviewCanvas,
    rom_backdrop: Option<(egui::TextureId, [usize; 2])>,
) {
    if let Some((id, _)) = rom_backdrop {
        // Flip horizontally + apply crisp high-altitude cobalt sky atmosphere over the real ROM skybox.
        let uv_flipped = Rect::from_min_max(pos2(1.0, 0.0), pos2(0.0, 1.0));
        painter.image(id, c.rect, uv_flipped, Color32::from_rgb(198, 228, 255));
        // Silky-smooth vertex-colored gradient washes (zero horizontal seam lines).
        let paint_vgrad = |y0: f32, y1: f32, top_col: Color32, bot_col: Color32| {
            let r = c.box_rect(0.0, y0, 400.0, y1 - y0);
            let mut mesh = egui::Mesh::default();
            mesh.colored_vertex(r.left_top(), top_col);
            mesh.colored_vertex(r.right_top(), top_col);
            mesh.colored_vertex(r.right_bottom(), bot_col);
            mesh.colored_vertex(r.left_bottom(), bot_col);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            painter.add(Shape::mesh(mesh));
        };
        paint_vgrad(
            0.0,
            108.0,
            Color32::from_rgba_unmultiplied(12, 62, 168, 96),
            Color32::from_rgba_unmultiplied(12, 62, 168, 0),
        );
        paint_vgrad(
            156.0,
            240.0,
            Color32::from_rgba_unmultiplied(235, 248, 255, 0),
            Color32::from_rgba_unmultiplied(235, 248, 255, 68),
        );
    } else {
        const BANDS: usize = 48;
        const AIR_STOPS: [(u8, u8, u8); 5] = [
            (10, 54, 148),
            (28, 112, 210),
            (84, 176, 242),
            (172, 222, 250),
            (232, 244, 255),
        ];
        for i in 0..BANDS {
            let t = i as f32 / (BANDS - 1) as f32;
            let scaled = t * (AIR_STOPS.len() - 1) as f32;
            let idx = (scaled.floor() as usize).min(AIR_STOPS.len() - 2);
            let f = scaled - idx as f32;
            let a = AIR_STOPS[idx];
            let b = AIR_STOPS[idx + 1];
            let col = Color32::from_rgb(
                (a.0 as f32 + (b.0 as f32 - a.0 as f32) * f).round() as u8,
                (a.1 as f32 + (b.1 as f32 - a.1 as f32) * f).round() as u8,
                (a.2 as f32 + (b.2 as f32 - a.2 as f32) * f).round() as u8,
            );
            let y0 = (i as f32 / BANDS as f32) * 240.0;
            let y1 = ((i + 1) as f32 / BANDS as f32) * 240.0 + 0.5;
            painter.rect_filled(c.box_rect(0.0, y0, 400.0, y1 - y0), CornerRadius::ZERO, col);
        }

        // Soft feathered sunlit clouds along the lower flight horizon.
        for &(cx, cy, r) in &[
            (46.0_f32, 198.0_f32, 46.0_f32),
            (118.0, 212.0, 56.0),
            (204.0, 218.0, 62.0),
            (288.0, 210.0, 56.0),
            (356.0, 196.0, 48.0),
        ] {
            for &(scale, alpha) in &[(1.35_f32, 26u8), (1.05, 42), (0.76, 62)] {
                painter.circle_filled(
                    c.pt(cx, cy),
                    c.u(r * scale),
                    Color32::from_rgba_unmultiplied(255, 255, 255, alpha),
                );
            }
        }
    }
}

/// Renders the shared 16:9 battle scene + HUD elements using cached real textures where
/// available and crisp Angel Land stylized vector fallbacks otherwise.
fn paint_hud_scene(
    painter: &egui::Painter,
    c: &HudPreviewCanvas,
    hud: &HudSettings,
    mode: HudCombatMode,
    tex: &ResolvedHudTextures,
    layout: &HudPreviewLayout,
) {
    let p = HudProfileView::from(hud, mode);

    // 1. Backdrop: Air Combat sky/clouds in Air mode; real battle frame or Angel Land temple in Ground mode.
    if mode == HudCombatMode::Air {
        paint_air_battle_backdrop(painter, c, tex.backdrop);
    } else if let Some((id, _)) = tex.backdrop {
        painter.image(id, c.rect, UV_FULL, Color32::WHITE);
    } else {
        const BANDS: usize = 12;
        const SKY_STOPS: [(u8, u8, u8); 5] = [
            (22, 82, 168),
            (56, 138, 218),
            (118, 192, 242),
            (186, 224, 248),
            (220, 236, 248),
        ];
        for i in 0..BANDS {
            let t = i as f32 / (BANDS - 1) as f32;
            let scaled = t * (SKY_STOPS.len() - 1) as f32;
            let idx = (scaled.floor() as usize).min(SKY_STOPS.len() - 2);
            let f = scaled - idx as f32;
            let a = SKY_STOPS[idx];
            let b = SKY_STOPS[idx + 1];
            let col = Color32::from_rgb(
                (a.0 as f32 + (b.0 as f32 - a.0 as f32) * f).round() as u8,
                (a.1 as f32 + (b.1 as f32 - a.1 as f32) * f).round() as u8,
                (a.2 as f32 + (b.2 as f32 - a.2 as f32) * f).round() as u8,
            );
            let y0 = (i as f32 / BANDS as f32) * 240.0;
            let y1 = ((i + 1) as f32 / BANDS as f32) * 240.0 + 0.6;
            painter.rect_filled(c.box_rect(0.0, y0, 400.0, y1 - y0), CornerRadius::ZERO, col);
        }

        // Sunlit cloud puffs & subtle Angel Land horizon columns.
        for &(cx, cy, r, a) in &[
            (54.0, 178.0, 34.0, 82u8),
            (96.0, 186.0, 28.0, 95),
            (150.0, 194.0, 36.0, 72),
            (212.0, 198.0, 40.0, 68),
            (278.0, 188.0, 34.0, 85),
            (342.0, 180.0, 38.0, 90),
            (198.0, 222.0, 66.0, 96),
            (310.0, 224.0, 56.0, 86),
            (82.0, 226.0, 58.0, 86),
        ] {
            painter.circle_filled(c.pt(cx, cy), c.u(r), Color32::from_rgba_unmultiplied(255, 255, 255, a));
        }
        let temple_col = Color32::from_rgba_unmultiplied(255, 248, 226, 62);
        painter.rect_filled(c.box_rect(164.0, 162.0, 72.0, 6.0), CornerRadius::same(1), temple_col);
        for col_x in [172.0, 186.0, 200.0, 214.0, 228.0] {
            painter.rect_filled(c.box_rect(col_x - 2.0, 146.0, 4.0, 16.0), CornerRadius::ZERO, temple_col);
        }
        painter.add(Shape::convex_polygon(
            vec![c.pt(160.0, 146.0), c.pt(200.0, 134.0), c.pt(240.0, 146.0)],
            temple_col,
            Stroke::NONE,
        ));

        // Faint center aiming reticle (classic KIU sight).
        let ret_c = c.pt(200.0, 118.0);
        let ret_stroke = Stroke::new(c.u(1.1).max(0.8), Color32::from_rgba_unmultiplied(235, 252, 255, 130));
        painter.circle_stroke(ret_c, c.u(12.0), ret_stroke);
        painter.circle_stroke(
            ret_c,
            c.u(4.5),
            Stroke::new(c.u(0.9).max(0.7), Color32::from_rgba_unmultiplied(180, 240, 255, 150)),
        );
        painter.circle_filled(ret_c, c.u(1.4).max(1.0), Color32::from_rgba_unmultiplied(255, 255, 255, 175));
        for &(dx, dy) in &[(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
            painter.line_segment(
                [c.pt(200.0 + dx * 6.5, 118.0 + dy * 6.5), c.pt(200.0 + dx * 15.0, 118.0 + dy * 15.0)],
                ret_stroke,
            );
        }
    }

    // Each mirrored island fades by the global HUD opacity times its own opacity
    // (the same product `zakuro_gpu::HudConfig::island_opacity` draws in-game).
    let global_op = p.hud_opacity.clamp(HudSettings::HUD_OPACITY_MIN, HudSettings::HUD_OPACITY_MAX);
    let elem_op = |v: f32| global_op * v.clamp(HudSettings::ELEMENT_OPACITY_MIN, HudSettings::ELEMENT_OPACITY_MAX);
    let master = p.hud_scale.clamp(HudSettings::HUD_SCALE_MIN, HudSettings::HUD_SCALE_MAX);

    // 2. Dialogue Portraits (flush to bottom-left / bottom-right corners, live-scaled by portrait_scale).
    if p.show_portraits {
        let [lx, ly, lw, lh] = layout.portrait_left;
        if let Some((id, sz)) = tex.portrait_left {
            let dst = fit_tex_in_rect(c.box_rect(lx, ly, lw, lh), sz, 0.0, 1.0);
            painter.image(id, dst, UV_FULL, Color32::WHITE);
        } else {
            draw_preview_portrait(painter, c, lx, ly, lw, lh, false);
        }
        let [rx, ry, rw, rh] = layout.portrait_right;
        if let Some((id, sz)) = tex.portrait_right {
            let dst = fit_tex_in_rect(c.box_rect(rx, ry, rw, rh), sz, 1.0, 1.0);
            painter.image(id, dst, UV_FULL, Color32::WHITE);
        } else {
            draw_preview_portrait(painter, c, rx, ry, rw, rh, true);
        }
    }

    // 3. Health Bar (pinned top-left, scaled independently by health_scale).
    if p.show_health {
        let [x, y, w, h] = layout.health;
        if let Some((id, sz)) = tex.health {
            let dst = fit_tex_in_rect(c.box_rect(x, y, w, h), sz, 0.0, 0.0);
            painter.image(id, dst, UV_FULL, Color32::WHITE);
        } else {
            draw_preview_health(painter, c, x, y, w, h);
        }
    }

    // 4. Score (pinned top-right, scaled independently by score_scale).
    if p.show_score {
        let [x, y, w, h] = layout.score;
        if let Some((id, sz)) = tex.score {
            let dst = fit_tex_in_rect(c.box_rect(x, y, w, h), sz, 1.0, 0.0);
            painter.image(id, dst, UV_FULL, Color32::WHITE);
        } else {
            draw_preview_score(painter, c, x, y, w, h);
        }
    }

    // 5. Counters.
    if p.show_counters {
        let op = elem_op(p.counters_opacity);
        let tint = white_alpha(op);
        let [x, y, w, h] = layout.counters;
        if let Some((id, sz)) = tex.counters {
            let dst = fit_tex_in_rect(c.box_rect(x, y, w, h), sz, 1.0, 0.0);
            painter.image(id, dst, UV_FULL, tint);
        } else {
            draw_preview_counters(painter, c, x, y, w, h, op);
        }
    }

    // 6. Buffs (Ground Combat only).
    if mode == HudCombatMode::Ground && p.show_buffs {
        let op = elem_op(p.buffs_opacity);
        let tint = white_alpha(op);
        let [x, y, w, h] = layout.buffs;
        if let Some((id, sz)) = tex.buffs {
            let dst = fit_tex_in_rect(c.box_rect(x, y, w, h), sz, 1.0, 0.0);
            painter.image(id, dst, UV_FULL, tint);
        } else {
            draw_preview_buffs(painter, c, x, y, w, h, op);
        }
    }

    // 7. Item Card (Ground & Air Combat — frosted pickup toast card or bare icon-only badge).
    if p.show_item_cards {
        let op = elem_op(p.item_card_opacity);
        let tint = white_alpha(op);
        let [x, y, w, h] = layout.item_card;
        if p.item_card_condensed {
            if let Some((id, sz)) = tex.item_card {
                let aspect = if sz[0] > 0 { sz[1] as f32 / sz[0] as f32 } else { 0.25 };
                let icon_uv = Rect::from_min_max(pos2(0.02, 0.04), pos2((aspect + 0.02).clamp(0.24, 0.34), 0.96));
                let dst = fit_tex_in_rect(c.box_rect(x, y, w, h), [1, 1], 0.5, 0.5);
                painter.image(id, dst, icon_uv, tint);
            } else {
                draw_preview_item_card_condensed(painter, c, x, y, w, h, op);
            }
        } else if let Some((id, sz)) = tex.item_card {
            let dst = fit_tex_in_rect(c.box_rect(x, y, w, h), sz, 1.0, 0.5);
            if tex.is_rom_extracted {
                // Authentic KIU translucent frosted light-grey rounded card (no dark pill or gold frame).
                let rr = (dst.height() * 0.18).clamp(3.0, 8.0) as u8;
                painter.rect_filled(dst, CornerRadius::same(rr), rgba_mul(228, 230, 234, 212, op));
                painter.rect_stroke(
                    dst,
                    CornerRadius::same(rr),
                    Stroke::new(0.9, rgba_mul(248, 250, 255, 130, op)),
                    StrokeKind::Inside,
                );
            }
            painter.image(id, dst, UV_FULL, tint);
            if tex.is_rom_extracted {
                let label_pos = pos2(dst.left() + dst.width() * 0.29, dst.center().y);
                let label_font = FontId::proportional((dst.height() * 0.44).clamp(6.0, 20.0));
                painter.text(
                    label_pos,
                    Align2::LEFT_CENTER,
                    "First Blade",
                    label_font,
                    rgba_mul(168, 24, 30, 245, op),
                );
            }
        } else {
            draw_preview_item_card(painter, c, x, y, w, h, op);
        }
    }

    // 8. Special Orbs (Air Combat) or Power Selector Bar + Power Label (Ground Combat).
    if p.show_powers {
        let op = elem_op(p.powers_opacity);
        let tint = white_alpha(op);
        let [x, y, w, h] = layout.powers;
        if mode == HudCombatMode::Air {
            if let Some((id, sz)) = tex.air_orbs {
                let dst = fit_tex_in_rect(c.box_rect(x, y, w, h), sz, 0.0, 0.5);
                painter.image(id, dst, UV_FULL, tint);
            } else {
                draw_preview_air_orbs(painter, c, x, y, w, h, op);
            }
        } else {
            let powers_eff_scale = (master * p.powers_scale).clamp(0.40, 2.0);
            if let Some((id, sz)) = tex.powers {
                let tray_slot = c.box_rect(x, layout.powers_tray_y, layout.powers_tray_w, layout.powers_tray_h);
                let dst = fit_tex_in_rect(tray_slot, sz, 0.0, 0.5);
                painter.image(id, dst, UV_FULL, tint);
            } else {
                draw_preview_powers(painter, c, x, layout.powers_tray_y, layout.powers_tray_w, layout.powers_tray_h, op);
            }
            if layout.powers_above_bar {
                draw_preview_power_bubble(painter, c, x, y, w, layout.powers_bubble_h, op, p.power_label_color);
            } else if p.power_label == HudPowerLabel::Bottom {
                draw_preview_power_bottom_label(
                    painter,
                    c,
                    layout.power_label,
                    op,
                    layout.power_label_eff_scale.min(powers_eff_scale),
                    p.power_label_color,
                );
            }
        }
    }

    // 9. Dialogue Subtitles (centered between portraits, drawn over portraits with dark drop shadow).
    if p.show_subtitles {
        draw_preview_subtitles(painter, c, layout.subtitles, layout.subtitles_eff_scale, p.subtitle_color);
    }
}

/// Draws a tiny vector icon representing Ground Combat (crossed blade) or Air Combat (angel wing/cloud)
/// without relying on platform emoji glyph coverage.
fn draw_combat_mode_icon(painter: &egui::Painter, center: Pos2, mode: HudCombatMode, color: Color32) {
    match mode {
        HudCombatMode::Ground => {
            // Crisp diagonal sword blade + crossguard.
            let s = 4.6;
            painter.line_segment(
                [pos2(center.x - s, center.y + s), pos2(center.x + s, center.y - s)],
                Stroke::new(1.8, color),
            );
            painter.line_segment(
                [pos2(center.x - s * 0.55, center.y + s * 0.10), pos2(center.x - s * 0.05, center.y + s * 0.60)],
                Stroke::new(1.5, color),
            );
        }
        HudCombatMode::Air => {
            // Crisp stylized sunlit cloud / wing silhouette.
            painter.circle_filled(pos2(center.x - 2.6, center.y + 1.0), 2.5, color);
            painter.circle_filled(pos2(center.x + 0.3, center.y - 0.6), 3.1, color);
            painter.circle_filled(pos2(center.x + 3.4, center.y + 1.0), 2.3, color);
            painter.rect_filled(
                Rect::from_min_max(pos2(center.x - 2.6, center.y + 0.6), pos2(center.x + 3.4, center.y + 3.4)),
                CornerRadius::ZERO,
                color,
            );
        }
    }
}

/// KIU-styled segmented toggle switching between `Ground Combat` and `Air Combat` HUD profiles.
fn draw_hud_combat_mode_switcher(ui: &mut Ui, mode: &mut HudCombatMode, compact: bool) -> bool {
    let mut changed = false;
    let seg_w = if compact { 104.0 } else { 126.0 };
    let seg_h = if compact { 25.0 } else { 28.0 };
    let total_size = vec2(seg_w * 2.0, seg_h);
    let (outer, _) = ui.allocate_exact_size(total_size, Sense::hover());

    if ui.is_rect_visible(outer) {
        let painter = ui.painter();
        painter.rect_filled(outer, CornerRadius::same(6), PAPER_LINE);
        let segments = [
            (HudCombatMode::Ground, "Ground Combat", Rect::from_min_size(outer.min, vec2(seg_w, seg_h))),
            (
                HudCombatMode::Air,
                "Air Combat",
                Rect::from_min_size(pos2(outer.min.x + seg_w, outer.min.y), vec2(seg_w, seg_h)),
            ),
        ];

        for (seg_mode, label, rect) in segments {
            let id = ui.id().with(("hud_combat_mode_seg", seg_mode as u8));
            let resp = ui.interact(rect, id, Sense::click());
            let active = *mode == seg_mode;
            let hovered = resp.hovered();
            if resp.clicked() && !active {
                *mode = seg_mode;
                changed = true;
            }
            let round = match seg_mode {
                HudCombatMode::Ground => CornerRadius { nw: 6, sw: 6, ne: 0, se: 0 },
                HudCombatMode::Air => CornerRadius { nw: 0, sw: 0, ne: 6, se: 6 },
            };
            let (fill, fg) = if active {
                (RED, Color32::WHITE)
            } else if hovered {
                (Color32::from_rgb(255, 250, 240), INK)
            } else {
                (PAPER_LINE, MUTED_INK)
            };
            painter.rect_filled(rect, round, fill);
            if active {
                // Warm gold bottom accent bar inside active KIU tab.
                let bar = Rect::from_min_max(pos2(rect.min.x + 4.0, rect.max.y - 2.6), pos2(rect.max.x - 4.0, rect.max.y - 0.8));
                painter.rect_filled(bar, CornerRadius::same(1), Color32::from_rgb(246, 206, 86));
            }
            let font = FontId::proportional(if compact { 11.5 } else { 12.5 });
            let galley = painter.layout_no_wrap(label.to_owned(), font, fg);
            let icon_w = 12.0;
            let content_w = icon_w + 5.0 + galley.size().x;
            let start_x = rect.center().x - content_w * 0.5;
            draw_combat_mode_icon(painter, pos2(start_x + 5.5, rect.center().y), seg_mode, fg);
            painter.galley(
                pos2(start_x + icon_w + 5.0, rect.center().y - galley.size().y * 0.5),
                galley,
                fg,
            );
            resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(match seg_mode {
                HudCombatMode::Ground => "Edit the Ground Combat (Land Battle) HUD layout and per-element sizes.",
                HudCombatMode::Air => "Edit the Air Combat (Flight Battle) HUD layout and per-element sizes.",
            });
        }

        // Crisp center divider + outer ink border.
        painter.line_segment(
            [pos2(outer.min.x + seg_w, outer.min.y + 1.0), pos2(outer.min.x + seg_w, outer.max.y - 1.0)],
            Stroke::new(1.1, INK),
        );
        painter.rect_stroke(outer, CornerRadius::same(6), Stroke::new(1.3, INK), StrokeKind::Inside);
    }

    changed
}

/// Inline slanted black Kid Icarus plate (without trailing vertical spacing) for horizontal toolbars.
fn plate_inline(ui: &mut Ui, name: &str) {
    let (slant, pad) = (4.0, 7.0);
    let galley = ui.painter().layout_no_wrap(name.to_owned(), FontId::proportional(11.0), Color32::WHITE);
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(2.0 * pad + slant, 8.0), Sense::hover());
    let points = vec![
        pos2(rect.min.x + slant, rect.min.y),
        rect.right_top(),
        pos2(rect.max.x - slant, rect.max.y),
        rect.left_bottom(),
    ];
    ui.painter().add(Shape::convex_polygon(points, INK, Stroke::NONE));
    ui.painter()
        .galley(pos2(rect.min.x + pad + slant / 2.0, rect.center().y - galley.size().y / 2.0), galley, Color32::WHITE);
}

fn draw_hud_preview(
    ui: &mut Ui,
    hud: &HudSettings,
    mode: HudCombatMode,
    hud_preview: &mut HudPreviewCache,
    open_editor: &mut bool,
) {
    let p = HudProfileView::from(hud, mode);
    let has_real = hud_preview.has_any_real_assets();
    let is_rom_extracted = hud_preview.is_rom_extracted();
    let cached_count = hud_preview.cached_count();
    let textures = ResolvedHudTextures::resolve(ui.ctx(), hud_preview);

    egui::Frame::new()
        .fill(PAPER_LINE)
        .stroke(Stroke::new(1.3, PAPER_SHADOW))
        .corner_radius(8)
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                plate_inline(
                    ui,
                    match mode {
                        HudCombatMode::Ground => "GROUND HUD PREVIEW",
                        HudCombatMode::Air => "AIR HUD PREVIEW",
                    },
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let summary = format!(
                        "{}  ·  Master {:.0}%  ·  Text {:.0}%  ·  Opacity {:.0}%",
                        p.preset.name(),
                        p.hud_scale * 100.0,
                        p.subtitle_scale * 100.0,
                        p.hud_opacity * 100.0,
                    );
                    ui.label(RichText::new(summary).small().color(MUTED_INK));
                });
            });
            ui.add_space(7.0);

            let avail_w = ui.available_width().max(200.0);
            let canvas_w = avail_w.min(392.0);
            let canvas_h = (canvas_w * 9.0 / 16.0).round().max(112.0);
            let lead = ((avail_w - canvas_w) * 0.5).max(0.0);

            let mut canvas_rect = Rect::NOTHING;
            let mut canvas_hovered = false;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if lead > 0.5 {
                    ui.add_space(lead);
                }
                let (rect, resp) = ui.allocate_exact_size(vec2(canvas_w, canvas_h), Sense::click());
                if resp.clicked() {
                    *open_editor = true;
                }
                canvas_hovered = resp.hovered();
                resp.on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Click to open the interactive HUD Layout Designer (drag to move, drag corners to resize).");
                canvas_rect = rect;
            });

            if ui.is_rect_visible(canvas_rect) {
                // Soft drop shadow on parchment beneath the framed 16:9 viewport.
                ui.painter().rect_filled(
                    canvas_rect.translate(vec2(2.0, 3.0)),
                    CornerRadius::same(4),
                    Color32::from_rgba_unmultiplied(64, 52, 40, 64),
                );

                let c = HudPreviewCanvas { rect: canvas_rect };
                let painter = ui.painter().with_clip_rect(canvas_rect);
                let layout = HudPreviewLayout::compute(hud, mode, &textures);
                paint_hud_scene(&painter, &c, hud, mode, &textures, &layout);

                // Crisp KIU dark ink outer stroke + warm-gold inner rule around the 16:9 viewport.
                let outer_stroke = if canvas_hovered {
                    Stroke::new(2.2, RED)
                } else {
                    Stroke::new(2.0, INK)
                };
                painter.rect_stroke(canvas_rect, CornerRadius::same(3), outer_stroke, StrokeKind::Inside);
                painter.rect_stroke(
                    canvas_rect.shrink(1.8),
                    CornerRadius::same(2),
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(238, 198, 92, 200)),
                    StrokeKind::Inside,
                );
            }

            ui.add_space(8.0);
            let (caption, caption_tip) = if is_rom_extracted {
                (
                    "Official ROM sprites · Click preview to arrange & resize",
                    format!(
                        "Displaying {cached_count}/{} official Kid Icarus: Uprising UI sprites extracted from your ROM.",
                        PreviewAssetKind::COUNT
                    ),
                )
            } else if has_real {
                (
                    "Live gameplay sprites · Click preview to arrange & resize",
                    format!(
                        "Displaying {cached_count}/{} real Kid Icarus: Uprising battle sprites.",
                        PreviewAssetKind::COUNT
                    ),
                )
            } else {
                (
                    "Stylized preview · Load ROM for official sprites",
                    "Load your Kid Icarus: Uprising ROM to extract official in-game HUD sprites for this preview."
                        .to_owned(),
                )
            };
            if avail_w >= 360.0 {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(RichText::new(caption).small().color(MUTED_INK))
                        .on_hover_text(caption_tip);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn_w = 196.0_f32.min(ui.available_width().max(132.0));
                        if parchment_button(ui, "Open HUD Layout Designer", vec2(btn_w, 28.0), true)
                            .on_hover_text("Open the full interactive 16:9 HUD Layout Designer.")
                            .clicked()
                        {
                            *open_editor = true;
                        }
                    });
                });
            } else {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                    ui.label(RichText::new(caption).small().color(MUTED_INK))
                        .on_hover_text(caption_tip);
                    let btn_w = 196.0_f32.min(ui.available_width().max(132.0));
                    if parchment_button(ui, "Open HUD Layout Designer", vec2(btn_w, 28.0), true)
                        .on_hover_text("Open the full interactive 16:9 HUD Layout Designer.")
                        .clicked()
                    {
                        *open_editor = true;
                    }
                });
            }
        });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditorWidget {
    Counters,
    Powers,
    PowerLabel,
    Buffs,
    ItemCard,
    Health,
    Score,
    Portraits,
    Subtitles,
}

impl EditorWidget {
    const ALL: [EditorWidget; 9] = [
        EditorWidget::Counters,
        EditorWidget::Powers,
        EditorWidget::PowerLabel,
        EditorWidget::Buffs,
        EditorWidget::ItemCard,
        EditorWidget::Health,
        EditorWidget::Score,
        EditorWidget::Portraits,
        EditorWidget::Subtitles,
    ];

    const AIR_ALL: [EditorWidget; 7] = [
        EditorWidget::Counters,
        EditorWidget::Powers,
        EditorWidget::ItemCard,
        EditorWidget::Health,
        EditorWidget::Score,
        EditorWidget::Portraits,
        EditorWidget::Subtitles,
    ];

    /// Display order for the visibility toggle pills strip beneath the preview canvas.
    const TOGGLE_ORDER: [EditorWidget; 9] = [
        EditorWidget::Health,
        EditorWidget::Score,
        EditorWidget::Counters,
        EditorWidget::Powers,
        EditorWidget::PowerLabel,
        EditorWidget::Buffs,
        EditorWidget::ItemCard,
        EditorWidget::Portraits,
        EditorWidget::Subtitles,
    ];

    const AIR_TOGGLE_ORDER: [EditorWidget; 7] = [
        EditorWidget::Health,
        EditorWidget::Score,
        EditorWidget::Counters,
        EditorWidget::Powers,
        EditorWidget::ItemCard,
        EditorWidget::Portraits,
        EditorWidget::Subtitles,
    ];

    fn for_mode(mode: HudCombatMode) -> &'static [EditorWidget] {
        match mode {
            HudCombatMode::Ground => &Self::ALL,
            HudCombatMode::Air => &Self::AIR_ALL,
        }
    }

    fn toggle_order(mode: HudCombatMode) -> &'static [EditorWidget] {
        match mode {
            HudCombatMode::Ground => &Self::TOGGLE_ORDER,
            HudCombatMode::Air => &Self::AIR_TOGGLE_ORDER,
        }
    }

    fn id_salt(self) -> &'static str {
        match self {
            EditorWidget::Counters => "hud_ed_counters",
            EditorWidget::Powers => "hud_ed_powers",
            EditorWidget::PowerLabel => "hud_ed_power_label",
            EditorWidget::Buffs => "hud_ed_buffs",
            EditorWidget::ItemCard => "hud_ed_item_card",
            EditorWidget::Health => "hud_ed_health",
            EditorWidget::Score => "hud_ed_score",
            EditorWidget::Portraits => "hud_ed_portraits",
            EditorWidget::Subtitles => "hud_ed_subtitles",
        }
    }

    fn label_for(self, mode: HudCombatMode) -> &'static str {
        match (self, mode) {
            (EditorWidget::Powers, HudCombatMode::Air) => "Special Orbs",
            (EditorWidget::Powers, HudCombatMode::Ground) => "Powers",
            (EditorWidget::PowerLabel, _) => "Power Name",
            (EditorWidget::Counters, _) => "Counters",
            (EditorWidget::Buffs, _) => "Buffs",
            (EditorWidget::ItemCard, _) => "Pickups",
            (EditorWidget::Health, _) => "Health",
            (EditorWidget::Score, _) => "Score",
            (EditorWidget::Portraits, _) => "Portraits",
            (EditorWidget::Subtitles, _) => "Subtitles",
        }
    }

    fn is_movable(self) -> bool {
        matches!(
            self,
            EditorWidget::Counters
                | EditorWidget::Powers
                | EditorWidget::PowerLabel
                | EditorWidget::Buffs
                | EditorWidget::ItemCard
                | EditorWidget::Subtitles
        )
    }

    fn is_movable_in(self, hud: &HudSettings, mode: HudCombatMode) -> bool {
        match (self, mode) {
            (EditorWidget::PowerLabel, HudCombatMode::Ground) => hud.power_label == HudPowerLabel::Bottom,
            (EditorWidget::PowerLabel, HudCombatMode::Air) => false,
            _ => self.is_movable(),
        }
    }

    fn is_resizable(self) -> bool {
        self != EditorWidget::PowerLabel
    }

    fn scale_range(self) -> std::ops::RangeInclusive<f32> {
        match self {
            EditorWidget::Portraits => HudSettings::PORTRAIT_SCALE_MIN..=HudSettings::PORTRAIT_SCALE_MAX,
            EditorWidget::Subtitles => HudSettings::SUBTITLE_SCALE_MIN..=HudSettings::SUBTITLE_SCALE_MAX,
            _ => HudSettings::ELEMENT_SCALE_MIN..=HudSettings::ELEMENT_SCALE_MAX,
        }
    }

    fn scale_in(self, hud: &HudSettings, mode: HudCombatMode) -> f32 {
        match mode {
            HudCombatMode::Ground => match self {
                EditorWidget::Health => hud.health_scale,
                EditorWidget::Score => hud.score_scale,
                EditorWidget::Counters => hud.counters_scale,
                EditorWidget::Powers | EditorWidget::PowerLabel => hud.powers_scale,
                EditorWidget::Buffs => hud.buffs_scale,
                EditorWidget::ItemCard => hud.item_card_scale,
                EditorWidget::Portraits => hud.portrait_scale,
                EditorWidget::Subtitles => hud.subtitle_scale,
            },
            HudCombatMode::Air => match self {
                EditorWidget::Health => hud.air.health_scale,
                EditorWidget::Score => hud.air.score_scale,
                EditorWidget::Counters => hud.air.counters_scale,
                EditorWidget::Powers => hud.air.powers_scale,
                EditorWidget::ItemCard => hud.air.item_card_scale,
                EditorWidget::Portraits => hud.air.portrait_scale,
                EditorWidget::Subtitles => hud.air.subtitle_scale,
                EditorWidget::Buffs | EditorWidget::PowerLabel => 1.0,
            },
        }
    }

    fn scale_mut_in<'a>(self, hud: &'a mut HudSettings, mode: HudCombatMode) -> Option<&'a mut f32> {
        if !self.is_resizable() {
            return None;
        }
        Some(match mode {
            HudCombatMode::Ground => match self {
                EditorWidget::Health => &mut hud.health_scale,
                EditorWidget::Score => &mut hud.score_scale,
                EditorWidget::Counters => &mut hud.counters_scale,
                EditorWidget::Powers => &mut hud.powers_scale,
                EditorWidget::Buffs => &mut hud.buffs_scale,
                EditorWidget::ItemCard => &mut hud.item_card_scale,
                EditorWidget::Portraits => &mut hud.portrait_scale,
                EditorWidget::Subtitles => &mut hud.subtitle_scale,
                EditorWidget::PowerLabel => unreachable!(),
            },
            HudCombatMode::Air => match self {
                EditorWidget::Health => &mut hud.air.health_scale,
                EditorWidget::Score => &mut hud.air.score_scale,
                EditorWidget::Counters => &mut hud.air.counters_scale,
                EditorWidget::Powers => &mut hud.air.powers_scale,
                EditorWidget::ItemCard => &mut hud.air.item_card_scale,
                EditorWidget::Portraits => &mut hud.air.portrait_scale,
                EditorWidget::Subtitles => &mut hud.air.subtitle_scale,
                EditorWidget::Buffs => &mut hud.buffs_scale,
                EditorWidget::PowerLabel => unreachable!(),
            },
        })
    }

    fn set_scale_in(self, hud: &mut HudSettings, mode: HudCombatMode, val: f32) {
        let Some(slot) = self.scale_mut_in(hud, mode) else {
            return;
        };
        let range = self.scale_range();
        let clamped = if val.is_finite() {
            val.clamp(*range.start(), *range.end())
        } else {
            1.0
        };
        *slot = clamped;
    }

    /// This element's own opacity (multiplied by the profile's HUD opacity), for the
    /// mirrored islands the HUD opacity fades; `None` for Health, Score, Portraits,
    /// PowerLabel, and Subtitles, which it does not touch, and for Buffs in Air Combat.
    fn opacity_mut_in<'a>(self, hud: &'a mut HudSettings, mode: HudCombatMode) -> Option<&'a mut f32> {
        match mode {
            HudCombatMode::Ground => match self {
                EditorWidget::Counters => Some(&mut hud.counters_opacity),
                EditorWidget::Powers => Some(&mut hud.powers_opacity),
                EditorWidget::Buffs => Some(&mut hud.buffs_opacity),
                EditorWidget::ItemCard => Some(&mut hud.item_card_opacity),
                _ => None,
            },
            HudCombatMode::Air => match self {
                EditorWidget::Counters => Some(&mut hud.air.counters_opacity),
                EditorWidget::Powers => Some(&mut hud.air.powers_opacity),
                EditorWidget::ItemCard => Some(&mut hud.air.item_card_opacity),
                _ => None,
            },
        }
    }

    fn is_visible_in(self, hud: &HudSettings, mode: HudCombatMode) -> bool {
        match mode {
            HudCombatMode::Ground => match self {
                EditorWidget::Counters => hud.show_counters,
                EditorWidget::Powers => hud.show_powers,
                EditorWidget::PowerLabel => hud.show_powers && hud.power_label != HudPowerLabel::Off,
                EditorWidget::Buffs => hud.show_buffs,
                EditorWidget::ItemCard => hud.show_item_cards,
                EditorWidget::Health => hud.show_health,
                EditorWidget::Score => hud.show_score,
                EditorWidget::Portraits => hud.show_portraits,
                EditorWidget::Subtitles => hud.show_subtitles,
            },
            HudCombatMode::Air => match self {
                EditorWidget::Counters => hud.air.show_counters,
                EditorWidget::Powers => hud.air.show_powers,
                EditorWidget::ItemCard => hud.air.show_item_cards,
                EditorWidget::Health => hud.air.show_health,
                EditorWidget::Score => hud.air.show_score,
                EditorWidget::Portraits => hud.air.show_portraits,
                EditorWidget::Subtitles => hud.air.show_subtitles,
                EditorWidget::Buffs | EditorWidget::PowerLabel => false,
            },
        }
    }

    fn set_visible_in(self, hud: &mut HudSettings, mode: HudCombatMode, visible: bool) {
        if self == EditorWidget::PowerLabel {
            if mode == HudCombatMode::Ground {
                if visible {
                    hud.show_powers = true;
                    if hud.power_label == HudPowerLabel::Off {
                        hud.power_label = HudPowerLabel::Bottom;
                    }
                } else {
                    hud.power_label = HudPowerLabel::Off;
                }
            }
            return;
        }
        let flag = match mode {
            HudCombatMode::Ground => match self {
                EditorWidget::Counters => &mut hud.show_counters,
                EditorWidget::Powers => &mut hud.show_powers,
                EditorWidget::Buffs => &mut hud.show_buffs,
                EditorWidget::ItemCard => &mut hud.show_item_cards,
                EditorWidget::Health => &mut hud.show_health,
                EditorWidget::Score => &mut hud.show_score,
                EditorWidget::Portraits => &mut hud.show_portraits,
                EditorWidget::Subtitles => &mut hud.show_subtitles,
                EditorWidget::PowerLabel => unreachable!(),
            },
            HudCombatMode::Air => match self {
                EditorWidget::Counters => &mut hud.air.show_counters,
                EditorWidget::Powers => &mut hud.air.show_powers,
                EditorWidget::ItemCard => &mut hud.air.show_item_cards,
                EditorWidget::Health => &mut hud.air.show_health,
                EditorWidget::Score => &mut hud.air.show_score,
                EditorWidget::Portraits => &mut hud.air.show_portraits,
                EditorWidget::Subtitles => &mut hud.air.show_subtitles,
                EditorWidget::Buffs => &mut hud.show_buffs,
                EditorWidget::PowerLabel => unreachable!(),
            },
        };
        *flag = visible;
    }

    fn toggle_visible_in(self, hud: &mut HudSettings, mode: HudCombatMode) {
        let next = !self.is_visible_in(hud, mode);
        self.set_visible_in(hud, mode, next);
    }

    fn rect_400(self, layout: &HudPreviewLayout) -> [f32; 4] {
        match self {
            EditorWidget::Counters => layout.counters,
            EditorWidget::Powers => layout.powers,
            EditorWidget::PowerLabel => layout.power_label,
            EditorWidget::Buffs => layout.buffs,
            EditorWidget::ItemCard => layout.item_card,
            EditorWidget::Health => layout.health,
            EditorWidget::Score => layout.score,
            EditorWidget::Portraits => layout.portrait_left,
            EditorWidget::Subtitles => layout.subtitles,
        }
    }

    fn anchor_in(self, hud: &HudSettings, mode: HudCombatMode) -> Option<HudCorner> {
        match (self, mode) {
            (EditorWidget::Counters, HudCombatMode::Ground) => Some(hud.counters_anchor),
            (EditorWidget::Powers, HudCombatMode::Ground) => Some(hud.powers_anchor),
            (EditorWidget::Buffs, HudCombatMode::Ground) => Some(hud.buffs_anchor),
            (EditorWidget::ItemCard, HudCombatMode::Ground) => Some(hud.item_card_anchor),
            (EditorWidget::Counters, HudCombatMode::Air) => Some(hud.air.counters_anchor),
            (EditorWidget::Powers, HudCombatMode::Air) => Some(hud.air.powers_anchor),
            (EditorWidget::ItemCard, HudCombatMode::Air) => Some(hud.air.item_card_anchor),
            _ => None,
        }
    }

    /// Returns the bounding-box corner that stays naturally pinned when scaling this
    /// widget under its current non-Custom anchor (`Default`, `TopLeft`, `TopRight`,
    /// `BottomLeft`, `BottomRight`), or `None` when the widget is at `Custom` or fixed.
    fn natural_anchor_corner(self, hud: &HudSettings, mode: HudCombatMode) -> Option<ResizeCorner> {
        let anchor = self.anchor_in(hud, mode)?;
        match anchor {
            HudCorner::Default => match self {
                EditorWidget::Counters | EditorWidget::Buffs | EditorWidget::ItemCard => Some(ResizeCorner::NE),
                EditorWidget::Powers => Some(ResizeCorner::NW),
                _ => None,
            },
            HudCorner::TopLeft => Some(ResizeCorner::NW),
            HudCorner::TopRight => Some(ResizeCorner::NE),
            HudCorner::BottomLeft => Some(ResizeCorner::SW),
            HudCorner::BottomRight => Some(ResizeCorner::SE),
            HudCorner::Custom => None,
        }
    }

    fn set_custom_screen_pos_in(
        self,
        hud: &mut HudSettings,
        mode: HudCombatMode,
        screen_pos: [f32; 2],
        screen_size: [f32; 2],
    ) {
        if self == EditorWidget::Subtitles {
            let offset = zakuro_gpu::hud::screen_pos_to_subtitle_offset(screen_pos, screen_size);
            match mode {
                HudCombatMode::Ground => hud.subtitle_offset = offset,
                HudCombatMode::Air => hud.air.subtitle_offset = offset,
            }
            return;
        }
        if self == EditorWidget::PowerLabel {
            if mode == HudCombatMode::Ground {
                hud.power_label = HudPowerLabel::Bottom;
                hud.power_label_offset = zakuro_gpu::hud::screen_pos_to_power_label_offset(screen_pos, screen_size);
            }
            return;
        }
        let w_5x3 = (screen_size[0] / PREVIEW_SCALE_X).max(0.0);
        let canon_x = zakuro_gpu::hud::screen_x_to_custom_x(screen_pos[0], w_5x3, PREVIEW_SCALE_X);
        self.set_custom_pos_in(hud, mode, [canon_x, screen_pos[1]]);
    }

    fn set_custom_pos_in(self, hud: &mut HudSettings, mode: HudCombatMode, pos: [f32; 2]) {
        match mode {
            HudCombatMode::Ground => match self {
                EditorWidget::Counters => {
                    hud.counters_anchor = HudCorner::Custom;
                    hud.counters_pos = pos;
                }
                EditorWidget::Powers => {
                    hud.powers_anchor = HudCorner::Custom;
                    hud.powers_pos = pos;
                }
                EditorWidget::Buffs => {
                    hud.buffs_anchor = HudCorner::Custom;
                    hud.buffs_pos = pos;
                }
                EditorWidget::ItemCard => {
                    hud.item_card_anchor = HudCorner::Custom;
                    hud.item_card_pos = pos;
                }
                EditorWidget::Health
                | EditorWidget::Score
                | EditorWidget::Portraits
                | EditorWidget::Subtitles
                | EditorWidget::PowerLabel => {}
            },
            HudCombatMode::Air => match self {
                EditorWidget::Counters => {
                    hud.air.counters_anchor = HudCorner::Custom;
                    hud.air.counters_pos = pos;
                }
                EditorWidget::Powers => {
                    hud.air.powers_anchor = HudCorner::Custom;
                    hud.air.powers_pos = pos;
                }
                EditorWidget::ItemCard => {
                    hud.air.item_card_anchor = HudCorner::Custom;
                    hud.air.item_card_pos = pos;
                }
                EditorWidget::Buffs
                | EditorWidget::Health
                | EditorWidget::Score
                | EditorWidget::Portraits
                | EditorWidget::Subtitles
                | EditorWidget::PowerLabel => {}
            },
        }
    }

    /// Resets this element's per-element scale and opacity (back to `100%`) and its
    /// position/anchor/text color (back to `Default` if movable or tinted).
    fn reset_element_in(self, hud: &mut HudSettings, mode: HudCombatMode) {
        self.set_scale_in(hud, mode, 1.0);
        if let Some(opacity) = self.opacity_mut_in(hud, mode) {
            *opacity = 1.0;
        }
        match mode {
            HudCombatMode::Ground => match self {
                EditorWidget::Counters => {
                    hud.counters_anchor = HudCorner::Default;
                    hud.counters_pos = HudSettings::DEFAULT_COUNTERS_POS;
                }
                EditorWidget::Powers => {
                    hud.powers_anchor = HudCorner::Default;
                    hud.powers_pos = HudSettings::DEFAULT_POWERS_POS;
                }
                EditorWidget::PowerLabel => {
                    hud.power_label_offset = zakuro_gpu::hud::DEFAULT_POWER_LABEL_OFFSET;
                    hud.power_label_color = zakuro_gpu::hud::DEFAULT_TEXT_COLOR;
                }
                EditorWidget::Buffs => {
                    hud.buffs_anchor = HudCorner::Default;
                    hud.buffs_pos = HudSettings::DEFAULT_BUFFS_POS;
                }
                EditorWidget::ItemCard => {
                    hud.item_card_anchor = HudCorner::Default;
                    hud.item_card_pos = if hud.item_card_condensed {
                        HudSettings::DEFAULT_ITEM_CARD_CONDENSED_POS
                    } else {
                        HudSettings::DEFAULT_ITEM_CARD_POS
                    };
                }
                EditorWidget::Subtitles => {
                    hud.subtitle_offset = zakuro_gpu::hud::DEFAULT_SUBTITLE_OFFSET;
                    hud.subtitle_color = zakuro_gpu::hud::DEFAULT_TEXT_COLOR;
                }
                EditorWidget::Health | EditorWidget::Score | EditorWidget::Portraits => {}
            },
            HudCombatMode::Air => match self {
                EditorWidget::Counters => {
                    hud.air.counters_anchor = HudCorner::Default;
                    hud.air.counters_pos = HudSettings::DEFAULT_COUNTERS_POS;
                }
                EditorWidget::Powers => {
                    hud.air.powers_anchor = HudCorner::Default;
                    hud.air.powers_pos = HudSettings::DEFAULT_POWERS_POS;
                }
                EditorWidget::ItemCard => {
                    hud.air.item_card_anchor = HudCorner::Default;
                    hud.air.item_card_pos = if hud.air.item_card_condensed {
                        HudSettings::DEFAULT_ITEM_CARD_CONDENSED_POS
                    } else {
                        HudSettings::DEFAULT_ITEM_CARD_POS
                    };
                }
                EditorWidget::Subtitles => {
                    hud.air.subtitle_offset = zakuro_gpu::hud::DEFAULT_SUBTITLE_OFFSET;
                    hud.air.subtitle_color = zakuro_gpu::hud::DEFAULT_TEXT_COLOR;
                }
                EditorWidget::Buffs
                | EditorWidget::PowerLabel
                | EditorWidget::Health
                | EditorWidget::Score
                | EditorWidget::Portraits => {}
            },
        }
    }

    fn position_readout_in(self, hud: &HudSettings, mode: HudCombatMode) -> String {
        let fmt_anchor = |anchor: HudCorner, pos: [f32; 2]| {
            if anchor == HudCorner::Custom {
                format!("Custom ({:.0}, {:.0})", pos[0], pos[1])
            } else {
                anchor.name().to_owned()
            }
        };
        let fmt_sub_offset = |off: [f32; 2]| {
            if off[0].abs() < 0.5 && off[1].abs() < 0.5 {
                "Bottom-Center".to_owned()
            } else {
                format!("Offset ({:+.0}, {:+.0})", off[0], off[1])
            }
        };
        match (self, mode) {
            (EditorWidget::Health, _) => "Pinned Top-Left".to_owned(),
            (EditorWidget::Score, _) => "Pinned Top-Right".to_owned(),
            (EditorWidget::Portraits, _) => "Pinned Bottom".to_owned(),
            (EditorWidget::Subtitles, HudCombatMode::Ground) => fmt_sub_offset(hud.subtitle_offset),
            (EditorWidget::Subtitles, HudCombatMode::Air) => fmt_sub_offset(hud.air.subtitle_offset),
            (EditorWidget::PowerLabel, HudCombatMode::Ground) => match hud.power_label {
                HudPowerLabel::Bottom => fmt_sub_offset(hud.power_label_offset),
                HudPowerLabel::AboveBar => "Above Powers Bar".to_owned(),
                HudPowerLabel::Off => "Hidden".to_owned(),
            },
            (EditorWidget::PowerLabel, HudCombatMode::Air) => "Ground only".to_owned(),
            (EditorWidget::Counters, HudCombatMode::Ground) => fmt_anchor(hud.counters_anchor, hud.counters_pos),
            (EditorWidget::Powers, HudCombatMode::Ground) => fmt_anchor(hud.powers_anchor, hud.powers_pos),
            (EditorWidget::Buffs, HudCombatMode::Ground) => fmt_anchor(hud.buffs_anchor, hud.buffs_pos),
            (EditorWidget::ItemCard, HudCombatMode::Ground) => fmt_anchor(hud.item_card_anchor, hud.item_card_pos),
            (EditorWidget::Counters, HudCombatMode::Air) => fmt_anchor(hud.air.counters_anchor, hud.air.counters_pos),
            (EditorWidget::Powers, HudCombatMode::Air) => fmt_anchor(hud.air.powers_anchor, hud.air.powers_pos),
            (EditorWidget::ItemCard, HudCombatMode::Air) => fmt_anchor(hud.air.item_card_anchor, hud.air.item_card_pos),
            (EditorWidget::Buffs, HudCombatMode::Air) => "Ground only".to_owned(),
        }
    }

    fn next_in(self, mode: HudCombatMode) -> Self {
        let list = Self::for_mode(mode);
        let idx = list.iter().position(|&w| w == self).unwrap_or(0);
        list[(idx + 1) % list.len()]
    }

    fn prev_in(self, mode: HudCombatMode) -> Self {
        let list = Self::for_mode(mode);
        let idx = list.iter().position(|&w| w == self).unwrap_or(0);
        list[(idx + list.len() - 1) % list.len()]
    }
}

/// Photoshop-style bounding-box corner resize handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResizeCorner {
    NW,
    NE,
    SW,
    SE,
}

impl ResizeCorner {
    const ALL: [ResizeCorner; 4] = [
        ResizeCorner::NW,
        ResizeCorner::NE,
        ResizeCorner::SW,
        ResizeCorner::SE,
    ];

    fn cursor(self) -> egui::CursorIcon {
        match self {
            ResizeCorner::NW | ResizeCorner::SE => egui::CursorIcon::ResizeNwSe,
            ResizeCorner::NE | ResizeCorner::SW => egui::CursorIcon::ResizeNeSw,
        }
    }

    fn opposite(self) -> Self {
        match self {
            ResizeCorner::NW => ResizeCorner::SE,
            ResizeCorner::NE => ResizeCorner::SW,
            ResizeCorner::SW => ResizeCorner::NE,
            ResizeCorner::SE => ResizeCorner::NW,
        }
    }

    fn point(self, r: Rect) -> Pos2 {
        match self {
            ResizeCorner::NW => r.left_top(),
            ResizeCorner::NE => r.right_top(),
            ResizeCorner::SW => r.left_bottom(),
            ResizeCorner::SE => r.right_bottom(),
        }
    }

    fn point_400(self, [x, y, w, h]: [f32; 4]) -> [f32; 2] {
        match self {
            ResizeCorner::NW => [x, y],
            ResizeCorner::NE => [x + w, y],
            ResizeCorner::SW => [x, y + h],
            ResizeCorner::SE => [x + w, y + h],
        }
    }

    fn id_suffix(self) -> &'static str {
        match self {
            ResizeCorner::NW => "nw",
            ResizeCorner::NE => "ne",
            ResizeCorner::SW => "sw",
            ResizeCorner::SE => "se",
        }
    }
}

/// Computes the new per-element scale and optional updated `[x, y]` position (in `400×240`
/// top-screen coordinates) for a Photoshop-style Free Transform corner resize drag.
///
/// - Movable elements (`Counters`, `Powers`, `Buffs`, `ItemCard`) scale cleanly around the
///   **opposite** corner (updating both scale and custom position clamped inside `[4..396] × [4..236]`).
/// - Fixed-corner elements (`Health`, `Score`, `Portraits`) scale cleanly around their native
///   screen corner anchor (`NW` for Health, `NE` for Score, `SW`/`SE` for Left/Right Portrait).
fn compute_corner_resize(
    widget: EditorWidget,
    corner: ResizeCorner,
    is_right_portrait: bool,
    start_rect: [f32; 4],
    start_scale: f32,
    pointer_400: [f32; 2],
) -> (f32, Option<[f32; 2]>) {
    let range = widget.scale_range();
    let s0 = start_scale.clamp(*range.start(), *range.end());
    let [x0, y0, w0, h0] = start_rect;
    if widget == EditorWidget::Subtitles {
        // Scale dialogue subtitles symmetrically around their bottom-center anchor so
        // dragging any corner handle resizes text cleanly in place without drifting off-center.
        let (ax, ay) = (x0 + w0 * 0.5, y0 + h0);
        let [cx0, cy0] = corner.point_400(start_rect);
        let vx0 = cx0 - ax;
        let vy0 = cy0 - ay;
        let v0_sq = vx0 * vx0 + vy0 * vy0;
        let ratio = if v0_sq > 1.0 {
            ((pointer_400[0] - ax) * vx0 + (pointer_400[1] - ay) * vy0) / v0_sq
        } else {
            1.0
        };
        let new_scale = (s0 * ratio).clamp(*range.start(), *range.end());
        return (new_scale, None);
    }
    let anchor_corner = match widget {
        EditorWidget::Health => ResizeCorner::NW,
        EditorWidget::Score => ResizeCorner::NE,
        EditorWidget::Portraits => {
            if is_right_portrait {
                ResizeCorner::SE
            } else {
                ResizeCorner::SW
            }
        }
        EditorWidget::Counters
        | EditorWidget::Powers
        | EditorWidget::PowerLabel
        | EditorWidget::Buffs
        | EditorWidget::ItemCard
        | EditorWidget::Subtitles => corner.opposite(),
    };

    let [ax, ay] = anchor_corner.point_400(start_rect);
    let [cx0, cy0] = corner.point_400(start_rect);
    let vx0 = cx0 - ax;
    let vy0 = cy0 - ay;
    let v0_sq = vx0 * vx0 + vy0 * vy0;

    let ratio = if v0_sq > 1.0 {
        ((pointer_400[0] - ax) * vx0 + (pointer_400[1] - ay) * vy0) / v0_sq
    } else {
        // Dragging the pinned corner on a fixed element: project relative to center outward.
        let ox = cx0 - (x0 + w0 * 0.5);
        let oy = cy0 - (y0 + h0 * 0.5);
        let o_sq = (ox * ox + oy * oy).max(1.0);
        1.0 + ((pointer_400[0] - cx0) * ox + (pointer_400[1] - cy0) * oy) / o_sq
    };

    let new_scale = (s0 * ratio).clamp(*range.start(), *range.end());
    if !widget.is_movable() {
        return (new_scale, None);
    }

    let factor = new_scale / s0.max(1e-4);
    let new_w = w0 * factor;
    let new_h = h0 * factor;
    let raw_pos = match anchor_corner {
        ResizeCorner::NW => [ax, ay],
        ResizeCorner::NE => [ax - new_w, ay],
        ResizeCorner::SW => [ax, ay - new_h],
        ResizeCorner::SE => [ax - new_w, ay - new_h],
    };
    (new_scale, Some(clamp_island_pos(raw_pos, [new_w, new_h], 0.0)))
}

#[derive(Clone, Debug)]
struct HudEditorState {
    selected: Option<EditorWidget>,
    snap_to_corners: bool,
    drag_widget: Option<EditorWidget>,
    drag_raw_pos: [f32; 2],
    resize_widget: Option<(EditorWidget, ResizeCorner, bool)>,
    resize_start_rect: [f32; 4],
    resize_start_scale: f32,
}

impl Default for HudEditorState {
    fn default() -> Self {
        Self {
            selected: Some(EditorWidget::Counters),
            snap_to_corners: true,
            drag_widget: None,
            drag_raw_pos: [0.0, 0.0],
            resize_widget: None,
            resize_start_rect: [0.0; 4],
            resize_start_scale: 1.0,
        }
    }
}

/// Applies optional gentle magnetic edge/corner/center snapping in `400×240` space and clamps
/// cleanly inside `[0..400] × [0..240]` so elements can hug any screen edge completely flush.
fn snap_and_clamp_island(
    raw: [f32; 2],
    size: [f32; 2],
    canvas_rect: Rect,
    snap_enabled: bool,
) -> ([f32; 2], Option<f32>, Option<f32>) {
    let [w, h] = size;
    let mut x = raw[0];
    let mut y = raw[1];
    let mut guide_x = None;
    let mut guide_y = None;

    if snap_enabled {
        const EDGE_MARGIN: f32 = 0.0;
        let thresh_x = (8.0 * 400.0 / canvas_rect.width().max(1.0)).clamp(3.0, 9.0);
        let thresh_y = (8.0 * 240.0 / canvas_rect.height().max(1.0)).clamp(3.0, 9.0);

        let x_candidates = [
            (EDGE_MARGIN, EDGE_MARGIN),
            ((400.0 - EDGE_MARGIN - w).max(0.0), 400.0 - EDGE_MARGIN),
            (((400.0 - w) * 0.5).max(0.0), 200.0),
        ];
        if let Some((target_x, gx)) = x_candidates
            .iter()
            .copied()
            .filter(|(tx, _)| (x - tx).abs() <= thresh_x)
            .min_by(|a, b| (x - a.0).abs().total_cmp(&(x - b.0).abs()))
        {
            x = target_x;
            guide_x = Some(gx);
        }

        let y_candidates = [
            (EDGE_MARGIN, EDGE_MARGIN),
            ((240.0 - EDGE_MARGIN - h).max(0.0), 240.0 - EDGE_MARGIN),
            (((240.0 - h) * 0.5).max(0.0), 120.0),
        ];
        if let Some((target_y, gy)) = y_candidates
            .iter()
            .copied()
            .filter(|(ty, _)| (y - ty).abs() <= thresh_y)
            .min_by(|a, b| (y - a.0).abs().total_cmp(&(y - b.0).abs()))
        {
            y = target_y;
            guide_y = Some(gy);
        }
    }

    (clamp_island_pos([x, y], size, 0.0), guide_x, guide_y)
}

fn draw_dashed_line(painter: &egui::Painter, a: Pos2, b: Pos2, stroke: Stroke, dash: f32, gap: f32) {
    let delta = b - a;
    let len = delta.length();
    if len <= 0.5 {
        return;
    }
    let dir = delta / len;
    let step = (dash + gap).max(2.0);
    let mut t = 0.0;
    while t < len {
        let seg_end = (t + dash).min(len);
        painter.line_segment([a + dir * t, a + dir * seg_end], stroke);
        t += step;
    }
}

fn draw_dashed_rect(painter: &egui::Painter, rect: Rect, stroke: Stroke, dash: f32, gap: f32) {
    draw_dashed_line(painter, rect.left_top(), rect.right_top(), stroke, dash, gap);
    draw_dashed_line(painter, rect.right_top(), rect.right_bottom(), stroke, dash, gap);
    draw_dashed_line(painter, rect.right_bottom(), rect.left_bottom(), stroke, dash, gap);
    draw_dashed_line(painter, rect.left_bottom(), rect.left_top(), stroke, dash, gap);
}

/// Draws a compact eye glyph (open when `visible`, slashed when hidden) using pure vector
/// primitives so it never depends on platform emoji font coverage.
fn draw_eye_glyph(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32, visible: bool) {
    let w = radius * 1.45;
    let h = radius * 0.85;
    let stroke = Stroke::new(1.2, color);
    // Diamond/almond eye contour.
    let pts = [
        pos2(center.x - w, center.y),
        pos2(center.x, center.y - h),
        pos2(center.x + w, center.y),
        pos2(center.x, center.y + h),
    ];
    for i in 0..4 {
        painter.line_segment([pts[i], pts[(i + 1) % 4]], stroke);
    }
    painter.circle_filled(center, (radius * 0.36).max(1.2), color);
    if !visible {
        painter.line_segment(
            [pos2(center.x - w, center.y + h), pos2(center.x + w, center.y - h)],
            Stroke::new(1.4, RED),
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum HudElementPillAction {
    None,
    ToggleVisible,
    Select,
}

/// KIU-styled parchment element chip with TWO separate click targets:
/// - Left `[✓]` checkbox zone toggles the element's visibility without forcing you to hunt in-canvas.
/// - Right element-name zone selects the element for inspection/resizing without toggling visibility.
fn hud_element_toggle_pill(
    ui: &mut Ui,
    id_salt: &str,
    label: &str,
    visible: bool,
    selected: bool,
    size: egui::Vec2,
    check_tip: &str,
    select_tip: &str,
) -> HudElementPillAction {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let check_zone_w = (size.y - 1.0).clamp(22.0, 26.0).min(size.x * 0.42);
    let check_hit_rect = Rect::from_min_max(rect.min, pos2(rect.min.x + check_zone_w, rect.max.y));
    let label_hit_rect = Rect::from_min_max(pos2(rect.min.x + check_zone_w, rect.min.y), rect.max);

    let check_resp = ui
        .interact(check_hit_rect, ui.id().with((id_salt, "chk")), Sense::click())
        .on_hover_text(check_tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let label_resp = ui
        .interact(label_hit_rect, ui.id().with((id_salt, "sel")), Sense::click())
        .on_hover_text(select_tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        let check_hovered = check_resp.hovered();
        let label_hovered = label_resp.hovered();
        let hovered = check_hovered || label_hovered;
        let active = check_resp.is_pointer_button_down_on() || label_resp.is_pointer_button_down_on();
        let round = CornerRadius::same(5);
        let painter = ui.painter();

        let press_y = if active { 1.0 } else { 0.0 };
        let btn_rect = rect.translate(vec2(0.0, press_y));
        let sep_x = btn_rect.min.x + check_zone_w;

        let (fill, stroke, text_color) = if visible {
            let fill = if active {
                PAPER_LINE
            } else if selected {
                Color32::from_rgb(255, 248, 232)
            } else if hovered {
                Color32::from_rgb(255, 250, 240)
            } else {
                PAPER
            };
            let stroke = if selected {
                Stroke::new(1.8, ORANGE)
            } else if hovered || active {
                Stroke::new(1.5, RED)
            } else {
                Stroke::new(1.2, INK)
            };
            (fill, stroke, INK)
        } else {
            let fill = if active {
                PAPER_SHADOW
            } else if hovered {
                Color32::from_rgb(248, 242, 232)
            } else {
                PAPER_LINE
            };
            let stroke = if selected {
                Stroke::new(1.6, ORANGE)
            } else if hovered || active {
                Stroke::new(1.4, RED)
            } else {
                Stroke::new(1.1, PAPER_SHADOW)
            };
            (fill, stroke, MUTED_INK)
        };

        painter.rect_filled(btn_rect, round, fill);
        if check_hovered {
            let chk_bg = Rect::from_min_max(btn_rect.min, pos2(sep_x, btn_rect.max.y)).shrink(1.0);
            painter.rect_filled(
                chk_bg,
                CornerRadius { nw: 4, sw: 4, ne: 0, se: 0 },
                Color32::from_rgba_unmultiplied(212, 34, 38, 28),
            );
        }
        painter.rect_stroke(btn_rect, round, stroke, StrokeKind::Inside);

        // Subtle vertical divider separating the independent checkbox hit area from the select label.
        painter.line_segment(
            [pos2(sep_x, btn_rect.min.y + 4.0), pos2(sep_x, btn_rect.max.y - 4.0)],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(110, 96, 82, 95)),
        );

        // Unmistakable square checkbox centered inside the dedicated left checkbox zone.
        let box_side = (btn_rect.height() * 0.54).clamp(11.0, 15.0);
        let box_x = btn_rect.min.x + (check_zone_w - box_side) * 0.5;
        let box_y = btn_rect.center().y - box_side * 0.5;
        let check_rect = Rect::from_min_size(pos2(box_x, box_y), vec2(box_side, box_side));
        let check_round = CornerRadius::same(2);
        if visible {
            let chk_fill = if check_hovered { Color32::from_rgb(232, 46, 50) } else { RED };
            painter.rect_filled(check_rect, check_round, chk_fill);
            painter.rect_stroke(check_rect, check_round, Stroke::new(1.1, INK), StrokeKind::Inside);
            // Crisp white checkmark vector inside the box.
            let p1 = pos2(check_rect.min.x + box_side * 0.22, check_rect.center().y + box_side * 0.02);
            let p2 = pos2(check_rect.min.x + box_side * 0.44, check_rect.max.y - box_side * 0.24);
            let p3 = pos2(check_rect.max.x - box_side * 0.18, check_rect.min.y + box_side * 0.24);
            let tick = Stroke::new(1.7, Color32::WHITE);
            painter.line_segment([p1, p2], tick);
            painter.line_segment([p2, p3], tick);
        } else {
            painter.rect_filled(check_rect, check_round, PAPER);
            painter.rect_stroke(
                check_rect,
                check_round,
                Stroke::new(1.2, if check_hovered { RED } else { Color32::from_rgba_unmultiplied(26, 20, 18, 165) }),
                StrokeKind::Inside,
            );
        }

        let font = FontId::proportional(if size.x < 88.0 { 10.6 } else if size.x < 104.0 { 11.2 } else { 12.0 });
        let galley = painter.layout_no_wrap(label.to_owned(), font, text_color);
        let text_x = sep_x + if size.x < 88.0 { 4.5 } else { 6.5 };
        let text_clip = Rect::from_min_max(pos2(sep_x + 2.0, btn_rect.min.y), pos2(btn_rect.max.x - 3.0, btn_rect.max.y));
        painter.with_clip_rect(text_clip).galley(
            pos2(text_x, btn_rect.center().y - galley.size().y * 0.5),
            galley,
            text_color,
        );
    }

    if check_resp.clicked() {
        HudElementPillAction::ToggleVisible
    } else if label_resp.clicked() {
        HudElementPillAction::Select
    } else {
        HudElementPillAction::None
    }
}

/// Hover text for a HUD element's own opacity slider.
fn element_opacity_hint(label: &str) -> String {
    format!(
        "Opacity of {} alone ({:.0}%–{:.0}%), applied on top of the HUD opacity.",
        label,
        HudSettings::ELEMENT_OPACITY_MIN * 100.0,
        HudSettings::ELEMENT_OPACITY_MAX * 100.0,
    )
}

/// Renders one labeled KIU red slider + crisp right-aligned percentage readout for the bottom strip.
fn hud_slider_control(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    hint: &str,
    col_w: f32,
) -> bool {
    let mut changed = false;
    ui.allocate_ui_with_layout(
        vec2(col_w, 24.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let text_w = ui
                .painter()
                .layout_no_wrap(label.to_owned(), FontId::proportional(13.0), INK)
                .size()
                .x
                .ceil();
            let label_w = (text_w + 4.0).clamp(58.0, (col_w * 0.40).max(66.0));
            let pct_w = 38.0_f32;
            let slider_w = (col_w - label_w - pct_w - 18.0).clamp(52.0, 160.0);

            ui.allocate_ui_with_layout(
                vec2(label_w, 22.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(RichText::new(label).color(INK)).on_hover_text(hint);
                },
            );

            ui.spacing_mut().slider_width = slider_w;
            if ui
                .add(egui::Slider::new(value, range).show_value(false))
                .on_hover_text(hint)
                .changed()
            {
                changed = true;
            }

            ui.allocate_ui_with_layout(
                vec2(pct_w, 22.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    ui.label(RichText::new(format!("{:.0}%", *value * 100.0)).strong().color(INK));
                },
            );
        },
    );
    changed
}

/// Draws a Photoshop-style crisp 8×8 white square corner resize handle with dark ink border
/// (and golden halo when hovered or actively dragged).
fn draw_resize_handle(painter: &egui::Painter, center: Pos2, active_or_hovered: bool) {
    let side = if active_or_hovered { 9.0 } else { 8.0 };
    let rect = Rect::from_center_size(center, vec2(side, side));
    if active_or_hovered {
        painter.rect_stroke(
            rect.expand(1.4),
            CornerRadius::same(2),
            Stroke::new(1.5, Color32::from_rgb(255, 224, 96)),
            StrokeKind::Outside,
        );
    }
    let fill = if active_or_hovered {
        Color32::from_rgb(255, 246, 204)
    } else {
        Color32::WHITE
    };
    painter.rect_filled(rect, CornerRadius::same(1), fill);
    painter.rect_stroke(rect, CornerRadius::same(1), Stroke::new(1.5, INK), StrokeKind::Inside);
}

/// Draws a crisp dark-ink & gold floating percentage pill (e.g. `125%`) while corner-resizing.
/// Curated high-contrast text color swatches for dialogue subtitles and power names.
const TEXT_COLOR_PRESETS: [(&str, [u8; 3]); 6] = [
    ("White (Default)", [255, 255, 255]),
    ("Warm Gold", [255, 224, 102]),
    ("Sky Cyan", [135, 232, 255]),
    ("Mint", [145, 255, 175]),
    ("Coral Pink", [255, 165, 195]),
    ("Lavender", [205, 175, 255]),
];

/// Compact row of KIU parchment-framed color swatches, an `egui` RGB picker button, and a
/// one-click Default reset when non-white. Returns `true` when `color` changed.
fn draw_text_color_picker(ui: &mut Ui, id_salt: &str, color: &mut [u8; 3], compact: bool) -> bool {
    let mut changed = false;
    ui.push_id(id_salt, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(if compact { 4.0 } else { 5.0 }, 4.0);
            let sz = if compact { 16.0 } else { 18.0 };
            for (name, rgb) in TEXT_COLOR_PRESETS {
                let selected = *color == rgb;
                let (rect, resp) = ui.allocate_exact_size(vec2(sz, sz), Sense::click());
                if ui.is_rect_visible(rect) {
                    let painter = ui.painter();
                    let fill = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                    let round = CornerRadius::same(4);
                    painter.rect_filled(rect, round, fill);
                    let stroke = if selected {
                        Stroke::new(2.0, RED)
                    } else if resp.hovered() {
                        Stroke::new(1.5, INK)
                    } else {
                        Stroke::new(1.0, Color32::from_rgba_unmultiplied(36, 30, 28, 170))
                    };
                    painter.rect_stroke(rect, round, stroke, StrokeKind::Inside);
                }
                if resp.on_hover_text(name).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    if *color != rgb {
                        *color = rgb;
                        changed = true;
                    }
                }
            }
            if ui
                .color_edit_button_srgb(color)
                .on_hover_text("Pick any custom RGB text color.")
                .changed()
            {
                changed = true;
            }
            if *color != zakuro_gpu::hud::DEFAULT_TEXT_COLOR {
                let reset_w = if compact { 44.0 } else { 56.0 };
                let reset_h = if compact { 20.0 } else { 22.0 };
                if parchment_button(ui, "Reset", vec2(reset_w, reset_h), false)
                    .on_hover_text("Restore default white text color.")
                    .clicked()
                {
                    *color = zakuro_gpu::hud::DEFAULT_TEXT_COLOR;
                    changed = true;
                }
            }
        });
    });
    changed
}

/// Reusable "PRESETS & BACKUP" section for exporting/importing portable `.toml` controller and UI presets.
fn draw_preset_transfer_section(
    ui: &mut Ui,
    menus: &Menus,
    actions: &mut Vec<Action>,
    primary_scope: PresetExportScope,
    id_salt: &str,
) {
    let col_w = label_col_width(ui);
    ui.add_space(12.0);
    plate(ui, "PRESETS & BACKUP");
    if let Some((is_err, msg)) = &menus.preset_notice {
        let (fill, stroke, fg) = if *is_err {
            (Color32::from_rgb(252, 232, 230), RED, RED)
        } else {
            (PAPER_LINE, PAPER_SHADOW, INK)
        };
        egui::Frame::new()
            .fill(fill)
            .stroke(Stroke::new(1.1, stroke))
            .corner_radius(6)
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(msg).small().color(fg));
            });
        ui.add_space(6.0);
    }
    let primary_label = match primary_scope {
        PresetExportScope::Controls => "Export Controls...",
        PresetExportScope::Ui => "Export UI & HUD...",
        PresetExportScope::Both => "Export Controls + UI...",
    };
    egui::Grid::new(id_salt)
        .num_columns(2)
        .min_col_width(col_w)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            row(
                ui,
                "Export preset",
                "Save your bindings, sensitivities, gyro, and/or HUD layout as a portable .toml file to share or back up (ROM paths and saves are never included).",
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                        let primary_btn = parchment_button(ui, primary_label, vec2(158.0, 28.0), false);
                        if primary_btn.clicked() {
                            actions.push(Action::ExportSettingsPreset(primary_scope));
                        }
                        if primary_scope != PresetExportScope::Both {
                            if parchment_button(ui, "Export Controls + UI...", vec2(174.0, 28.0), false)
                                .on_hover_text("Export both controller/keyboard controls and HUD/UI layout in one .toml file.")
                                .clicked()
                            {
                                actions.push(Action::ExportSettingsPreset(PresetExportScope::Both));
                            }
                        }
                        primary_btn
                    })
                    .inner
                },
            );
            row(
                ui,
                "Import preset",
                "Load a shared Controls, UI & HUD, or combined .toml preset file. Only the sections inside the file are updated; ROM path, graphics, audio, and saves stay untouched.",
                |ui| {
                    let resp = parchment_button(ui, "Import Preset (.toml)...", vec2(174.0, 28.0), false);
                    if resp.clicked() {
                        actions.push(Action::ImportSettingsPreset);
                    }
                    resp
                },
            );
        });
}

fn draw_live_scale_pill(painter: &egui::Painter, anchor: Pos2, canvas_rect: Rect, scale: f32) {
    let text = format!("{:.0}%", scale * 100.0);
    let font = FontId::proportional(12.0);
    let galley = painter.layout_no_wrap(text, font, Color32::from_rgb(255, 232, 128));
    let pill_w = galley.size().x + 14.0;
    let pill_h = 22.0;
    let x = (anchor.x - pill_w * 0.5)
        .clamp(canvas_rect.min.x + 6.0, (canvas_rect.max.x - pill_w - 6.0).max(canvas_rect.min.x + 6.0));
    let y = (anchor.y - pill_h - 10.0)
        .clamp(canvas_rect.min.y + 6.0, (canvas_rect.max.y - pill_h - 6.0).max(canvas_rect.min.y + 6.0));
    let rect = Rect::from_min_size(pos2(x, y), vec2(pill_w, pill_h));
    let round = CornerRadius::same(11);
    painter.rect_filled(rect.translate(vec2(1.0, 2.0)), round, Color32::from_rgba_unmultiplied(12, 10, 8, 120));
    painter.rect_filled(rect, round, Color32::from_rgba_unmultiplied(26, 20, 18, 238));
    painter.rect_stroke(rect, round, Stroke::new(1.4, Color32::from_rgb(246, 206, 86)), StrokeKind::Inside);
    painter.galley(
        pos2(rect.center().x - galley.size().x * 0.5, rect.center().y - galley.size().y * 0.5),
        galley,
        Color32::from_rgb(255, 232, 128),
    );
}

/// Unified Kid Icarus: Uprising parchment HUD Layout Designer modal.
fn draw_expanded_hud_editor(
    ctx: &egui::Context,
    hud: &mut HudSettings,
    mode: &mut HudCombatMode,
    hud_preview: &mut HudPreviewCache,
    open: &mut bool,
    vis: f32,
    interactive: bool,
) {
    let screen = ctx.content_rect();
    if screen.width() < 64.0 || screen.height() < 64.0 {
        return;
    }

    let state_id = egui::Id::new("kiu_hud_editor_state");
    let mut state = ctx.data_mut(|d| d.get_temp_mut_or_default::<HudEditorState>(state_id).clone());
    let mut manual_change = false;

    let active_widgets = EditorWidget::for_mode(*mode);
    if state.selected.is_some_and(|w| !active_widgets.contains(&w)) {
        state.selected = Some(EditorWidget::Powers);
        state.drag_widget = None;
        state.resize_widget = None;
    }

    let textures = ResolvedHudTextures::resolve(ctx, hud_preview);

    if interactive {
        // Keyboard shortcuts inside the HUD Layout Designer (Esc closes, Tab cycles widgets,
        // Arrow keys nudge selected movable widget, +/- resizes selected element by 5%,
        // Space/H toggles visibility, R/Backspace resets element position & scale).
        let (esc, tab_fwd, tab_rev, nudge_x, nudge_y, scale_delta, toggle_vis_key, reset_key) = ctx.input(|i| {
            let shift = i.modifiers.shift;
            let step = if shift { 8.0_f32 } else { 2.0_f32 };
            let mut dx = 0.0_f32;
            let mut dy = 0.0_f32;
            if i.key_pressed(egui::Key::ArrowLeft) {
                dx -= step;
            }
            if i.key_pressed(egui::Key::ArrowRight) {
                dx += step;
            }
            if i.key_pressed(egui::Key::ArrowUp) {
                dy -= step;
            }
            if i.key_pressed(egui::Key::ArrowDown) {
                dy += step;
            }
            let mut ds = 0.0_f32;
            if i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals) {
                ds += 0.05;
            }
            if i.key_pressed(egui::Key::Minus) {
                ds -= 0.05;
            }
            let tab = i.key_pressed(egui::Key::Tab);
            (
                i.key_pressed(egui::Key::Escape),
                tab && !shift,
                tab && shift,
                dx,
                dy,
                ds,
                i.key_pressed(egui::Key::Space) || i.key_pressed(egui::Key::H),
                i.key_pressed(egui::Key::R) || i.key_pressed(egui::Key::Backspace),
            )
        });

        if esc {
            *open = false;
            state.drag_widget = None;
            state.resize_widget = None;
            ctx.data_mut(|d| d.insert_temp(state_id, state));
            return;
        }
        if tab_fwd {
            state.selected = Some(state.selected.map_or(EditorWidget::Counters, |w| w.next_in(*mode)));
        } else if tab_rev {
            state.selected = Some(state.selected.map_or(EditorWidget::Portraits, |w| w.prev_in(*mode)));
        }

        let key_layout = HudPreviewLayout::compute(hud, *mode, &textures);

        if let Some(sel) = state.selected {
            if toggle_vis_key {
                sel.toggle_visible_in(hud, *mode);
                manual_change = true;
            }
            if reset_key {
                sel.reset_element_in(hud, *mode);
                manual_change = true;
            }
            if scale_delta != 0.0 && sel.is_resizable() {
                let cur = sel.scale_in(hud, *mode);
                sel.set_scale_in(hud, *mode, cur + scale_delta);
                manual_change = true;
            }
            if (nudge_x != 0.0 || nudge_y != 0.0) && sel.is_movable_in(hud, *mode) {
                let [cx, cy, cw, ch] = sel.rect_400(&key_layout);
                let next = clamp_island_pos([cx + nudge_x, cy + nudge_y], [cw, ch], 0.0);
                sel.set_custom_screen_pos_in(hud, *mode, next, [cw, ch]);
                manual_change = true;
            }
        }

        if manual_change {
            hud.sync_preset_for(*mode);
        }
    }

    // Size the unified parchment card generously while staying cleanly inside every viewport:
    // - `wide_compact`: landscape phones & short handheld screens (`w >= 680`, `h < 640`), using a
    //   side-by-side split so the 16:9 canvas fills most of the card height & width while element
    //   checkboxes and size sliders sit in a scrollable right sidebar.
    // - `narrow`: portrait phones & compact windows (`w < 680`), full-width canvas in a ScrollArea.
    // - desktop (`w >= 680`, `h >= 640`): classic centered 16:9 canvas with bottom inspector strips.
    let narrow = screen.width() < 680.0;
    let wide_compact = !narrow && screen.height() < 640.0;
    let max_card_w = if wide_compact {
        (screen.width() - 24.0).clamp(320.0, 1140.0)
    } else {
        (screen.width() - 36.0).clamp(320.0, 1100.0)
    };
    let max_card_h = if wide_compact {
        (screen.height() - 16.0).clamp(320.0, 760.0)
    } else {
        (screen.height() - 28.0).clamp(320.0, 760.0)
    };
    let max_inner_w = (max_card_w - 2.0 * MARGIN as f32).max(240.0);

    let (inner_w, sidebar_w, body_h, canvas_w, canvas_h) = if wide_compact {
        let iw = max_inner_w;
        let sb_w = (iw * 0.29).clamp(235.0, 296.0);
        let col_gap = 12.0_f32;
        let left_w = (iw - sb_w - col_gap).max(260.0);
        let bh = (max_card_h - 2.0 * MARGIN as f32 - 68.0).max(180.0);
        let (cw, ch) = if left_w / 16.0 <= bh / 9.0 {
            (left_w.floor(), (left_w * 9.0 / 16.0).floor())
        } else {
            ((bh * 16.0 / 9.0).floor(), bh.floor())
        };
        (iw, sb_w, bh, cw, ch)
    } else if narrow {
        let iw = max_inner_w;
        let cw = (iw - 12.0).max(180.0);
        let ch = (cw * 9.0 / 16.0).floor();
        (iw, 0.0, 0.0, cw.floor(), ch)
    } else {
        let chrome_h = 296.0_f32;
        let max_canvas_h = (max_card_h - chrome_h).max(108.0);
        let ideal_canvas_w = (max_canvas_h * 16.0 / 9.0).floor().min(max_inner_w);
        let min_inner_w = 820.0_f32.min(max_inner_w);
        let iw = ideal_canvas_w.max(min_inner_w).min(max_inner_w);
        let (cw, ch) = if iw / 16.0 <= max_canvas_h / 9.0 {
            (iw.floor(), (iw * 9.0 / 16.0).floor())
        } else {
            ((max_canvas_h * 16.0 / 9.0).floor(), max_canvas_h.floor())
        };
        (iw, 0.0, 0.0, cw, ch)
    };
    let card_w = inner_w + 2.0 * MARGIN as f32;

    let frame = parchment_frame(MARGIN, vis);

    egui::Window::new("HUD Layout")
        .id(egui::Id::new("kiu_hud_editor"))
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .interactable(vis >= 0.95 && interactive)
        .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .frame(frame)
        .min_width(card_w)
        .max_width(card_w)
        .max_height(max_card_h)
        .show(ctx, |ui| {
            ui.multiply_opacity(vis);
            paper(ui.visuals_mut());
            ui.set_width(inner_w);

            // 1. Header: desktop & portrait get the full KIU heart-and-ribbon title;
            // wide_compact folds the title into the compact top toolbar to maximize canvas height.
            if !wide_compact {
                let (title, _) = ui.allocate_exact_size(vec2(inner_w, 40.0), Sense::hover());
                heavy_title(ui.painter(), "HUD LAYOUT", title.center().x, title.min.y, 1.0);
                ui.add_space(5.0);
            }

            let copy_target = match *mode {
                HudCombatMode::Ground => HudCombatMode::Air,
                HudCombatMode::Air => HudCombatMode::Ground,
            };
            let copy_label = if wide_compact && inner_w < 820.0 {
                match copy_target {
                    HudCombatMode::Air => "→ Air",
                    HudCombatMode::Ground => "→ Ground",
                }
            } else {
                match copy_target {
                    HudCombatMode::Air => "Copy → Air",
                    HudCombatMode::Ground => "Copy → Ground",
                }
            };
            let reset_active_layout = |hud: &mut HudSettings, cur_mode: HudCombatMode| {
                for &w in EditorWidget::for_mode(cur_mode) {
                    w.reset_element_in(hud, cur_mode);
                }
            };

            let draw_top_left =
                |ui: &mut Ui, hud: &mut HudSettings, mode: &mut HudCombatMode, state: &mut HudEditorState| {
                    if wide_compact {
                        plate_inline(ui, if inner_w >= 880.0 { "HUD LAYOUT" } else { "HUD" });
                    }
                    if draw_hud_combat_mode_switcher(ui, mode, narrow || wide_compact) {
                        state.drag_widget = None;
                        state.resize_widget = None;
                        let list = EditorWidget::for_mode(*mode);
                        if state.selected.is_some_and(|w| !list.contains(&w)) {
                            state.selected = Some(EditorWidget::Powers);
                        }
                    }
                    ui.add_space(if wide_compact { 2.0 } else { 4.0 });
                    let cur_preset = hud.preset_for(*mode);
                    egui::ComboBox::from_id_salt("kiu_hud_ed_preset")
                        .width(if narrow || wide_compact { 78.0 } else { 94.0 })
                        .selected_text(cur_preset.name())
                        .show_ui(ui, |ui| {
                            for preset in HudPreset::ALL {
                                if ui.selectable_label(cur_preset == preset, preset.name()).clicked() {
                                    hud.apply_preset_for(*mode, preset);
                                }
                            }
                        });
                    ui.checkbox(&mut state.snap_to_corners, "Snap")
                        .on_hover_text("Gently snap dragged HUD elements to screen edges, corners, and centerlines.");
                };

            let handle_hit_size = if wide_compact || narrow { 18.0_f32 } else { 14.0_f32 };

            let draw_interactive_canvas =
                |ui: &mut Ui,
                 canvas_rect: Rect,
                 hud: &mut HudSettings,
                 cur_mode: HudCombatMode,
                 state: &mut HudEditorState,
                 manual_change: &mut bool| {
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(egui::Id::new("kiu_hud_editor_canvas_rect"), canvas_rect);
                    });

                    // Soft drop shadow on parchment beneath the framed 16:9 viewport.
                    ui.painter().rect_filled(
                        canvas_rect.translate(vec2(2.5, 3.5)),
                        CornerRadius::same(4),
                        Color32::from_rgba_unmultiplied(64, 52, 40, 72),
                    );

                    let c = HudPreviewCanvas { rect: canvas_rect };
                    let painter = ui.painter().with_clip_rect(canvas_rect);

                    if *manual_change {
                        hud.sync_preset_for(cur_mode);
                    }
                    let active_list = EditorWidget::for_mode(cur_mode);
                    let hit_layout = HudPreviewLayout::compute(hud, cur_mode, &textures);

                    let to_400 = |p: Pos2| -> [f32; 2] {
                        [
                            (p.x - canvas_rect.min.x) * (400.0 / canvas_rect.width().max(1.0)),
                            (p.y - canvas_rect.min.y) * (240.0 / canvas_rect.height().max(1.0)),
                        ]
                    };

                    // 3a. Hit-test 4 corner resize handles of the selected widget FIRST
                    // so corner drags cleanly take precedence over interior move drags.
                    let mut hovered_handle: Option<(EditorWidget, ResizeCorner, bool)> = None;
                    let mut resizing_active = false;
                    if let Some(sel) = state.selected {
                        if active_list.contains(&sel) && sel.is_resizable() {
                            let boxes: Vec<([f32; 4], bool)> = if sel == EditorWidget::Portraits {
                                vec![(hit_layout.portrait_left, false), (hit_layout.portrait_right, true)]
                            } else {
                                vec![(sel.rect_400(&hit_layout), false)]
                            };
                            for (rect_400, is_right_portrait) in boxes {
                                let screen_box = c.box_rect(rect_400[0], rect_400[1], rect_400[2], rect_400[3]);
                                for corner in ResizeCorner::ALL {
                                    let center = corner.point(screen_box);
                                    let hit_rect =
                                        Rect::from_center_size(center, vec2(handle_hit_size, handle_hit_size));
                                    let hid = egui::Id::new((
                                        sel.id_salt(),
                                        if is_right_portrait { "r" } else { "l" },
                                        "resize",
                                        corner.id_suffix(),
                                    ));
                                    let hresp = ui.interact(hit_rect, hid, Sense::drag());
                                    if hresp.drag_started() {
                                        state.drag_widget = None;
                                        state.resize_widget = Some((sel, corner, is_right_portrait));
                                        state.resize_start_rect = rect_400;
                                        state.resize_start_scale = sel.scale_in(hud, cur_mode);
                                    }
                                    if hresp.dragged() {
                                        if state.resize_widget != Some((sel, corner, is_right_portrait)) {
                                            state.resize_widget = Some((sel, corner, is_right_portrait));
                                            state.resize_start_rect = rect_400;
                                            state.resize_start_scale = sel.scale_in(hud, cur_mode);
                                        }
                                        if let Some(ptr) = hresp.interact_pointer_pos() {
                                            let p400 = to_400(ptr);
                                            let (new_scale, new_pos) = compute_corner_resize(
                                                sel,
                                                corner,
                                                is_right_portrait,
                                                state.resize_start_rect,
                                                state.resize_start_scale,
                                                p400,
                                            );
                                            sel.set_scale_in(hud, cur_mode, new_scale);
                                            if sel.is_movable()
                                                && sel.natural_anchor_corner(hud, cur_mode) != Some(corner.opposite())
                                            {
                                                if let Some(pos) = new_pos {
                                                    let factor = new_scale / state.resize_start_scale.max(1e-4);
                                                    let new_w = state.resize_start_rect[2] * factor;
                                                    let new_h = state.resize_start_rect[3] * factor;
                                                    sel.set_custom_screen_pos_in(hud, cur_mode, pos, [new_w, new_h]);
                                                }
                                            }
                                            *manual_change = true;
                                        }
                                        resizing_active = true;
                                        hovered_handle = Some((sel, corner, is_right_portrait));
                                        ui.ctx().set_cursor_icon(corner.cursor());
                                    } else if hresp.hovered() {
                                        hovered_handle = Some((sel, corner, is_right_portrait));
                                        ui.ctx().set_cursor_icon(corner.cursor());
                                    }
                                    if hresp.drag_stopped()
                                        && state.resize_widget == Some((sel, corner, is_right_portrait))
                                    {
                                        state.resize_widget = None;
                                    }
                                }
                            }
                        }
                    }

                    // 3b. Process widget body hit-testing & drag-and-drop (skipped while resizing a corner).
                    let mut active_guide_x: Option<f32> = None;
                    let mut active_guide_y: Option<f32> = None;
                    let mut hovered_flags = [false; EditorWidget::ALL.len()];
                    let mut dragged_flags = [false; EditorWidget::ALL.len()];

                    for (idx, widget) in active_list.iter().copied().enumerate() {
                        // When Power Name is attached inside the Powers speech bubble (`AboveBar`),
                        // it is not a separate free-floating element on the canvas.
                        if widget == EditorWidget::PowerLabel
                            && cur_mode == HudCombatMode::Ground
                            && hud.power_label == HudPowerLabel::AboveBar
                        {
                            continue;
                        }
                        let [wx, wy, ww, wh] = widget.rect_400(&hit_layout);
                        let w_rect = c.box_rect(wx, wy, ww, wh);
                        let movable = widget.is_movable_in(hud, cur_mode);
                        let sense = if movable {
                            Sense::click_and_drag()
                        } else {
                            Sense::click()
                        };
                        let resp = ui.interact(w_rect, egui::Id::new(widget.id_salt()), sense);

                        let right_resp = if widget == EditorWidget::Portraits {
                            let [rx, ry, rw, rh] = hit_layout.portrait_right;
                            let r_rect = c.box_rect(rx, ry, rw, rh);
                            Some(ui.interact(r_rect, egui::Id::new("hud_ed_portraits_right"), Sense::click()))
                        } else {
                            None
                        };

                        let clicked = resp.clicked() || right_resp.as_ref().is_some_and(egui::Response::clicked);
                        let double_clicked = resp.double_clicked()
                            || right_resp.as_ref().is_some_and(egui::Response::double_clicked);
                        let right_clicked = resp.secondary_clicked()
                            || right_resp.as_ref().is_some_and(egui::Response::secondary_clicked);

                        if clicked && !resizing_active {
                            state.selected = Some(widget);
                        }
                        if right_clicked && !resizing_active {
                            state.selected = Some(widget);
                            widget.toggle_visible_in(hud, cur_mode);
                            *manual_change = true;
                        }
                        if double_clicked && !resizing_active {
                            state.selected = Some(widget);
                            widget.reset_element_in(hud, cur_mode);
                            state.drag_widget = None;
                            *manual_change = true;
                        }

                        if movable && !resizing_active {
                            if resp.drag_started() {
                                state.selected = Some(widget);
                                state.drag_widget = Some(widget);
                                state.drag_raw_pos = [wx, wy];
                            }
                            if resp.dragged() {
                                state.selected = Some(widget);
                                if state.drag_widget != Some(widget) {
                                    state.drag_widget = Some(widget);
                                    state.drag_raw_pos = [wx, wy];
                                }
                                let delta = resp.drag_delta();
                                state.drag_raw_pos[0] += delta.x * (400.0 / canvas_rect.width().max(1.0));
                                state.drag_raw_pos[1] += delta.y * (240.0 / canvas_rect.height().max(1.0));

                                let (snapped, gx, gy) = snap_and_clamp_island(
                                    state.drag_raw_pos,
                                    [ww, wh],
                                    canvas_rect,
                                    state.snap_to_corners,
                                );
                                active_guide_x = gx;
                                active_guide_y = gy;
                                widget.set_custom_screen_pos_in(hud, cur_mode, snapped, [ww, wh]);
                                *manual_change = true;
                            }
                            if resp.drag_stopped() && state.drag_widget == Some(widget) {
                                state.drag_widget = None;
                            }
                        }

                        hovered_flags[idx] = resp.hovered()
                            || resp.dragged()
                            || right_resp.as_ref().is_some_and(egui::Response::hovered);
                        dragged_flags[idx] = resp.dragged();

                        if hovered_flags[idx] && hovered_handle.is_none() && !resizing_active {
                            ui.ctx().set_cursor_icon(if resp.dragged() {
                                egui::CursorIcon::Grabbing
                            } else if movable {
                                egui::CursorIcon::Grab
                            } else {
                                egui::CursorIcon::PointingHand
                            });
                        }
                    }

                    if *manual_change {
                        hud.sync_preset_for(cur_mode);
                    }
                    let layout = HudPreviewLayout::compute(hud, cur_mode, &textures);

                    // Paint live battle scene & visible HUD sprites/widgets at their updated positions & scales.
                    paint_hud_scene(&painter, &c, hud, cur_mode, &textures, &layout);

                    // Paint ghost outlines for hidden widgets + bounding box + 4 corner resize handles
                    // + KIU parchment floating selection pill (or live `%` pill while resizing).
                    for (idx, widget) in active_list.iter().copied().enumerate() {
                        if widget == EditorWidget::PowerLabel
                            && cur_mode == HudCombatMode::Ground
                            && hud.power_label == HudPowerLabel::AboveBar
                        {
                            continue;
                        }
                        let visible = widget.is_visible_in(hud, cur_mode);
                        let elem_scale = widget.scale_in(hud, cur_mode);
                        let [wx, wy, ww, wh] = widget.rect_400(&layout);
                        let draw_rect = c.box_rect(wx, wy, ww, wh);
                        let right_rect = if widget == EditorWidget::Portraits {
                            let [rx, ry, rw, rh] = layout.portrait_right;
                            Some(c.box_rect(rx, ry, rw, rh))
                        } else {
                            None
                        };

                        let w_label = widget.label_for(cur_mode);
                        let tag_text = if !visible {
                            format!("{w_label} · Hidden")
                        } else if !widget.is_resizable() {
                            w_label.to_owned()
                        } else {
                            format!("{w_label} · {:.0}%", elem_scale * 100.0)
                        };
                        let label_galley = painter.layout_no_wrap(tag_text, FontId::proportional(11.5), INK);
                        let action_text = if visible { "Hide" } else { "Show" };
                        let action_w = 54.0_f32;
                        let action_h = 18.0_f32;
                        let pill_h = 24.0_f32;
                        let pill_w = (11.0 + label_galley.size().x + 9.0 + action_w + 5.0)
                            .min((canvas_rect.width() - 12.0).max(96.0));
                        let pill_x = (draw_rect.center().x - pill_w * 0.5).clamp(
                            canvas_rect.min.x + 6.0,
                            (canvas_rect.max.x - pill_w - 6.0).max(canvas_rect.min.x + 6.0),
                        );
                        let pill_y = if draw_rect.max.y + 8.0 + pill_h <= canvas_rect.max.y - 6.0 {
                            draw_rect.max.y + 8.0
                        } else {
                            (draw_rect.min.y - pill_h - 8.0).max(canvas_rect.min.y + 6.0)
                        };
                        let pill_rect = Rect::from_min_size(pos2(pill_x, pill_y), vec2(pill_w, pill_h));
                        let action_rect = Rect::from_min_size(
                            pos2(pill_rect.max.x - action_w - 4.0, pill_rect.center().y - action_h * 0.5),
                            vec2(action_w, action_h),
                        );

                        let is_selected = state.selected == Some(widget);
                        let is_dragged = dragged_flags[idx];
                        let is_resizing_this = state.resize_widget.is_some_and(|(w, _, _)| w == widget);
                        let pointer_in_pill =
                            ui.input(|i| i.pointer.hover_pos().is_some_and(|p| pill_rect.expand(5.0).contains(p)));
                        let show_chrome = hovered_flags[idx] || is_selected || pointer_in_pill || is_resizing_this;

                        if !visible {
                            let ghost_fill =
                                Color32::from_rgba_unmultiplied(24, 20, 18, if show_chrome { 138 } else { 92 });
                            let ghost_stroke = Stroke::new(
                                if show_chrome { 1.6 } else { 1.2 },
                                if show_chrome {
                                    Color32::from_rgb(246, 206, 86)
                                } else {
                                    Color32::from_rgba_unmultiplied(243, 235, 221, 175)
                                },
                            );
                            painter.rect_filled(draw_rect, CornerRadius::same(3), ghost_fill);
                            draw_dashed_rect(&painter, draw_rect, ghost_stroke, 5.0, 4.0);
                            painter.text(
                                draw_rect.center(),
                                Align2::CENTER_CENTER,
                                format!("{w_label} (Hidden)"),
                                FontId::proportional((draw_rect.height() * 0.24).clamp(9.0, 12.0)),
                                PAPER,
                            );
                            if let Some(r_rect) = right_rect {
                                painter.rect_filled(r_rect, CornerRadius::same(3), ghost_fill);
                                draw_dashed_rect(&painter, r_rect, ghost_stroke, 5.0, 4.0);
                                painter.text(
                                    r_rect.center(),
                                    Align2::CENTER_CENTER,
                                    "Portraits (Hidden)",
                                    FontId::proportional((r_rect.height() * 0.14).clamp(9.0, 11.5)),
                                    PAPER,
                                );
                            }
                        }

                        if show_chrome {
                            let border_col = if is_dragged || is_resizing_this {
                                Color32::from_rgb(255, 226, 108)
                            } else if is_selected {
                                Color32::from_rgb(246, 206, 86)
                            } else {
                                Color32::from_rgba_unmultiplied(246, 206, 86, 215)
                            };
                            let border_w = if is_selected || is_dragged || is_resizing_this { 2.0 } else { 1.5 };

                            painter.rect_stroke(
                                draw_rect,
                                CornerRadius::same(2),
                                Stroke::new(border_w + 1.5, Color32::from_rgba_unmultiplied(26, 20, 18, 165)),
                                StrokeKind::Outside,
                            );
                            painter.rect_stroke(
                                draw_rect,
                                CornerRadius::same(1),
                                Stroke::new(border_w, border_col),
                                StrokeKind::Outside,
                            );
                            if widget.is_resizable() {
                                for corner in ResizeCorner::ALL {
                                    let active = hovered_handle == Some((widget, corner, false))
                                        || state.resize_widget == Some((widget, corner, false));
                                    draw_resize_handle(&painter, corner.point(draw_rect), active);
                                }
                            }

                            if let Some(r_rect) = right_rect {
                                painter.rect_stroke(
                                    r_rect,
                                    CornerRadius::same(2),
                                    Stroke::new(border_w + 1.5, Color32::from_rgba_unmultiplied(26, 20, 18, 165)),
                                    StrokeKind::Outside,
                                );
                                painter.rect_stroke(
                                    r_rect,
                                    CornerRadius::same(1),
                                    Stroke::new(border_w, border_col),
                                    StrokeKind::Outside,
                                );
                                for corner in ResizeCorner::ALL {
                                    let active = hovered_handle == Some((widget, corner, true))
                                        || state.resize_widget == Some((widget, corner, true));
                                    draw_resize_handle(&painter, corner.point(r_rect), active);
                                }
                            }

                            if is_resizing_this {
                                let anchor_pt = if state.resize_widget.is_some_and(|(_, _, is_r)| is_r) {
                                    right_rect.unwrap_or(draw_rect).center_top()
                                } else {
                                    draw_rect.center_top()
                                };
                                draw_live_scale_pill(&painter, anchor_pt, canvas_rect, elem_scale);
                            } else if !resizing_active {
                                let pill_round = CornerRadius::same(12);
                                painter.rect_filled(
                                    pill_rect.translate(vec2(1.5, 2.0)),
                                    pill_round,
                                    Color32::from_rgba_unmultiplied(26, 20, 18, 115),
                                );
                                painter.rect_filled(pill_rect, pill_round, Color32::from_rgb(248, 242, 230));
                                painter.rect_stroke(pill_rect, pill_round, Stroke::new(1.3, INK), StrokeKind::Inside);

                                painter.galley(
                                    pos2(pill_rect.min.x + 10.0, pill_rect.center().y - label_galley.size().y * 0.5),
                                    label_galley,
                                    INK,
                                );

                                let action_resp = ui.interact(
                                    action_rect,
                                    egui::Id::new((widget.id_salt(), "eye_pill")),
                                    Sense::click(),
                                );
                                if action_resp.clicked() {
                                    state.selected = Some(widget);
                                    widget.toggle_visible_in(hud, cur_mode);
                                    *manual_change = true;
                                }
                                let act_hovered = action_resp.hovered();
                                let (act_bg, act_stroke, act_fg) = if !visible || act_hovered {
                                    (
                                        if act_hovered { Color32::from_rgb(236, 46, 48) } else { RED },
                                        Stroke::new(1.1, INK),
                                        Color32::WHITE,
                                    )
                                } else {
                                    (
                                        PAPER_LINE,
                                        Stroke::new(1.1, Color32::from_rgba_unmultiplied(26, 20, 18, 125)),
                                        INK,
                                    )
                                };
                                let act_round = CornerRadius::same(9);
                                painter.rect_filled(action_rect, act_round, act_bg);
                                painter.rect_stroke(action_rect, act_round, act_stroke, StrokeKind::Inside);
                                draw_eye_glyph(
                                    &painter,
                                    pos2(action_rect.min.x + 12.0, action_rect.center().y),
                                    3.8,
                                    act_fg,
                                    visible,
                                );
                                painter.text(
                                    pos2(action_rect.min.x + 22.5, action_rect.center().y),
                                    Align2::LEFT_CENTER,
                                    action_text,
                                    FontId::proportional(10.5),
                                    act_fg,
                                );
                                action_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                            }
                        }
                    }

                    // Active magnetic snap guide lines while dragging.
                    let guide_stroke = Stroke::new(1.2, Color32::from_rgba_unmultiplied(255, 224, 96, 200));
                    if let Some(gx) = active_guide_x {
                        draw_dashed_line(&painter, c.pt(gx, 0.0), c.pt(gx, 240.0), guide_stroke, 6.0, 4.0);
                    }
                    if let Some(gy) = active_guide_y {
                        draw_dashed_line(&painter, c.pt(0.0, gy), c.pt(400.0, gy), guide_stroke, 6.0, 4.0);
                    }

                    // Crisp KIU double frame: dark ink outer stroke + thin warm-gold inner rule.
                    painter.rect_stroke(canvas_rect, CornerRadius::same(3), Stroke::new(2.2, INK), StrokeKind::Inside);
                    painter.rect_stroke(
                        canvas_rect.shrink(2.0),
                        CornerRadius::same(2),
                        Stroke::new(1.2, Color32::from_rgb(238, 198, 92)),
                        StrokeKind::Inside,
                    );
                };

            let render_element_pill =
                |ui: &mut Ui,
                 widget: EditorWidget,
                 hud: &mut HudSettings,
                 cur_mode: HudCombatMode,
                 state: &mut HudEditorState,
                 manual_change: &mut bool,
                 pill_size: egui::Vec2| {
                    let visible = widget.is_visible_in(hud, cur_mode);
                    let selected = state.selected == Some(widget);
                    let label = widget.label_for(cur_mode);
                    let check_tip = if visible {
                        format!("Hide {label} on the {} HUD.", cur_mode.name())
                    } else {
                        format!("Show {label} on the {} HUD.", cur_mode.name())
                    };
                    let select_tip = format!("Select {label} to resize or reset it without toggling visibility.");
                    match hud_element_toggle_pill(
                        ui,
                        widget.id_salt(),
                        label,
                        visible,
                        selected,
                        pill_size,
                        &check_tip,
                        &select_tip,
                    ) {
                        HudElementPillAction::ToggleVisible => {
                            widget.toggle_visible_in(hud, cur_mode);
                            state.selected = Some(widget);
                            *manual_change = true;
                        }
                        HudElementPillAction::Select => {
                            state.selected = Some(widget);
                        }
                        HudElementPillAction::None => {}
                    }
                };

            if wide_compact {
                // Wide-short mobile/handheld layout: compact single-row toolbar + side-by-side
                // large 16:9 canvas on the left & scrollable checkbox/inspector sidebar on the right.
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                    draw_top_left(ui, hud, mode, &mut state);

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        if parchment_button(ui, "← Done", vec2(74.0, 26.0), true).clicked() {
                            *open = false;
                        }
                        if parchment_button(ui, "Reset", vec2(62.0, 26.0), false)
                            .on_hover_text("Reset all element positions and individual sizes for this combat mode.")
                            .clicked()
                        {
                            reset_active_layout(hud, *mode);
                            manual_change = true;
                        }
                        let copy_w = if inner_w < 820.0 { 72.0 } else { 104.0 };
                        if parchment_button(ui, copy_label, vec2(copy_w, 26.0), false)
                            .on_hover_text(format!(
                                "Copy shared HUD positions, visibility, and sizes from {} to {}.",
                                mode.name(),
                                copy_target.name()
                            ))
                            .clicked()
                        {
                            hud.copy_profile(*mode, copy_target);
                        }
                    });
                });

                ui.add_space(6.0);

                let cur_mode = *mode;
                let left_w = (inner_w - sidebar_w - 12.0).max(canvas_w);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;

                    // Left column: generously sized 16:9 canvas filling almost full body height.
                    ui.allocate_ui_with_layout(
                        vec2(left_w, body_h),
                        egui::Layout::top_down(egui::Align::Center),
                        |ui| {
                            let v_pad = ((body_h - canvas_h) * 0.5).max(0.0);
                            if v_pad > 0.5 {
                                ui.add_space(v_pad);
                            }
                            let (canvas_rect, _) = ui.allocate_exact_size(vec2(canvas_w, canvas_h), Sense::hover());
                            draw_interactive_canvas(ui, canvas_rect, hud, cur_mode, &mut state, &mut manual_change);
                        },
                    );

                    // Right column: scrollable inspector with separate element checkboxes + size/global controls.
                    ui.allocate_ui_with_layout(
                        vec2(sidebar_w, body_h),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("kiu_hud_ed_side_scroll")
                                .max_height(body_h)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    let sb_inner_w = (sidebar_w - 10.0).max(200.0);
                                    ui.set_width(sb_inner_w);
                                    ui.spacing_mut().item_spacing = vec2(6.0, 5.0);

                                    ui.horizontal(|ui| {
                                        plate_inline(ui, "ELEMENTS");
                                        ui.label(RichText::new("✓ show  ·  tap select").small().color(MUTED_INK));
                                    });

                                    let toggle_list = EditorWidget::toggle_order(cur_mode);
                                    for &widget in toggle_list {
                                        render_element_pill(
                                            ui,
                                            widget,
                                            hud,
                                            cur_mode,
                                            &mut state,
                                            &mut manual_change,
                                            vec2(sb_inner_w, 26.0),
                                        );
                                    }

                                    ui.add_space(4.0);

                                    // Selected element inspector card.
                                    let sel = state.selected.unwrap_or(EditorWidget::Counters);
                                    let sel_label = sel.label_for(cur_mode);
                                    let sel_pos = sel.position_readout_in(hud, cur_mode);
                                    let sel_range = sel.scale_range();
                                    let sel_slider_label = if sel == EditorWidget::Subtitles {
                                        "Text scale"
                                    } else {
                                        "Size"
                                    };
                                    let sel_hint = format!(
                                        "Individual size for {} ({:.0}%–{:.0}%).",
                                        sel_label,
                                        *sel_range.start() * 100.0,
                                        *sel_range.end() * 100.0,
                                    );
                                    let sel_opacity_hint = element_opacity_hint(sel_label);
                                    egui::Frame::new()
                                        .fill(PAPER_LINE)
                                        .stroke(Stroke::new(1.1, PAPER_SHADOW))
                                        .corner_radius(6)
                                        .inner_margin(Margin::symmetric(8, 6))
                                        .show(ui, |ui| {
                                            let box_w = (sb_inner_w - 16.0).max(160.0);
                                            ui.set_width(box_w);
                                            ui.horizontal(|ui| {
                                                plate_inline(ui, &sel_label.to_uppercase());
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        ui.label(RichText::new(&sel_pos).small().color(MUTED_INK));
                                                    },
                                                );
                                            });
                                            if let Some(scale_mut) = sel.scale_mut_in(hud, cur_mode) {
                                                if hud_slider_control(
                                                    ui,
                                                    sel_slider_label,
                                                    scale_mut,
                                                    sel_range.clone(),
                                                    &sel_hint,
                                                    box_w,
                                                ) {
                                                    manual_change = true;
                                                }
                                            }
                                            if let Some(opacity) = sel.opacity_mut_in(hud, cur_mode) {
                                                if hud_slider_control(
                                                    ui,
                                                    "Opacity",
                                                    opacity,
                                                    HudSettings::ELEMENT_OPACITY_MIN..=HudSettings::ELEMENT_OPACITY_MAX,
                                                    &sel_opacity_hint,
                                                    box_w,
                                                ) {
                                                    manual_change = true;
                                                }
                                            }
                                            if sel == EditorWidget::Subtitles {
                                                let (off, color) = match cur_mode {
                                                    HudCombatMode::Ground => (&mut hud.subtitle_offset, &mut hud.subtitle_color),
                                                    HudCombatMode::Air => (&mut hud.air.subtitle_offset, &mut hud.air.subtitle_color),
                                                };
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 6.0;
                                                    ui.label(RichText::new("Offset X").small().color(INK));
                                                    if ui
                                                        .add(
                                                            egui::DragValue::new(&mut off[0])
                                                                .speed(1.0)
                                                                .range(
                                                                    HudSettings::SUBTITLE_OFFSET_X_MIN
                                                                        ..=HudSettings::SUBTITLE_OFFSET_X_MAX,
                                                                )
                                                                .max_decimals(0),
                                                        )
                                                        .changed()
                                                    {
                                                        manual_change = true;
                                                    }
                                                    ui.label(RichText::new("Y").small().color(INK));
                                                    if ui
                                                        .add(
                                                            egui::DragValue::new(&mut off[1])
                                                                .speed(1.0)
                                                                .range(
                                                                    HudSettings::SUBTITLE_OFFSET_Y_MIN
                                                                        ..=HudSettings::SUBTITLE_OFFSET_Y_MAX,
                                                                )
                                                                .max_decimals(0),
                                                        )
                                                        .changed()
                                                    {
                                                        manual_change = true;
                                                    }
                                                });
                                                ui.horizontal(|ui| {
                                                    ui.label(RichText::new("Color").small().color(INK));
                                                    if draw_text_color_picker(ui, "hud_ed_sub_col_sb", color, true) {
                                                        manual_change = true;
                                                    }
                                                });
                                            } else if sel == EditorWidget::PowerLabel && cur_mode == HudCombatMode::Ground {
                                                ui.horizontal(|ui| {
                                                    ui.label(RichText::new("Style").small().color(INK));
                                                    egui::ComboBox::from_id_salt("hud_ed_pl_mode_sb")
                                                        .width(106.0)
                                                        .selected_text(hud.power_label.name())
                                                        .show_ui(ui, |ui| {
                                                            for pl_mode in HudPowerLabel::ALL {
                                                                if ui
                                                                    .selectable_value(&mut hud.power_label, pl_mode, pl_mode.name())
                                                                    .changed()
                                                                {
                                                                    manual_change = true;
                                                                }
                                                            }
                                                        });
                                                });
                                                if hud.power_label == HudPowerLabel::Bottom {
                                                    ui.horizontal(|ui| {
                                                        ui.spacing_mut().item_spacing.x = 6.0;
                                                        ui.label(RichText::new("Offset X").small().color(INK));
                                                        if ui
                                                            .add(
                                                                egui::DragValue::new(&mut hud.power_label_offset[0])
                                                                    .speed(1.0)
                                                                    .range(
                                                                        HudSettings::POWER_LABEL_OFFSET_X_MIN
                                                                            ..=HudSettings::POWER_LABEL_OFFSET_X_MAX,
                                                                    )
                                                                    .max_decimals(0),
                                                            )
                                                            .changed()
                                                        {
                                                            manual_change = true;
                                                        }
                                                        ui.label(RichText::new("Y").small().color(INK));
                                                        if ui
                                                            .add(
                                                                egui::DragValue::new(&mut hud.power_label_offset[1])
                                                                    .speed(1.0)
                                                                    .range(
                                                                        HudSettings::POWER_LABEL_OFFSET_Y_MIN
                                                                            ..=HudSettings::POWER_LABEL_OFFSET_Y_MAX,
                                                                    )
                                                                    .max_decimals(0),
                                                            )
                                                            .changed()
                                                        {
                                                            manual_change = true;
                                                        }
                                                    });
                                                }
                                                ui.horizontal(|ui| {
                                                    ui.label(RichText::new("Color").small().color(INK));
                                                    if draw_text_color_picker(ui, "hud_ed_pl_col_sb", &mut hud.power_label_color, true) {
                                                        manual_change = true;
                                                    }
                                                });
                                            }
                                            if parchment_button(ui, "Reset Element", vec2(box_w, 24.0), false)
                                                .on_hover_text("Reset this element's size and opacity to 100% and position to Default.")
                                                .clicked()
                                            {
                                                sel.reset_element_in(hud, cur_mode);
                                                manual_change = true;
                                            }
                                        });

                                    ui.add_space(4.0);

                                    let (master_scale_mut, opacity_mut, show_items, condensed_mut) = match cur_mode {
                                        HudCombatMode::Ground => (
                                            &mut hud.hud_scale,
                                            &mut hud.hud_opacity,
                                            hud.show_item_cards,
                                            &mut hud.item_card_condensed,
                                        ),
                                        HudCombatMode::Air => (
                                            &mut hud.air.hud_scale,
                                            &mut hud.air.hud_opacity,
                                            hud.air.show_item_cards,
                                            &mut hud.air.item_card_condensed,
                                        ),
                                    };
                                    if hud_slider_control(
                                        ui,
                                        "Master scale",
                                        master_scale_mut,
                                        HudSettings::HUD_SCALE_MIN..=HudSettings::HUD_SCALE_MAX,
                                        "Global HUD size multiplier (60%–140%).",
                                        sb_inner_w,
                                    ) {
                                        manual_change = true;
                                    }
                                    if hud_slider_control(
                                        ui,
                                        "HUD opacity",
                                        opacity_mut,
                                        HudSettings::HUD_OPACITY_MIN..=HudSettings::HUD_OPACITY_MAX,
                                        "Transparency of battle HUD islands (30%–100%).",
                                        sb_inner_w,
                                    ) {
                                        manual_change = true;
                                    }
                                    ui.add_enabled_ui(show_items, |ui| {
                                        if ui.checkbox(condensed_mut, "Condensed pickups").changed() {
                                            manual_change = true;
                                        }
                                    });
                                });
                        },
                    );
                });
            } else {
                let mut draw_body = |ui: &mut Ui| {
                    // 2. Top Toolbar Row: [Ground Combat | Air Combat] switcher + Preset + Snap + Copy + Reset + Done.
                    if !narrow {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = vec2(7.0, 4.0);
                            draw_top_left(ui, hud, mode, &mut state);

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if parchment_button(ui, "← Done", vec2(88.0, 28.0), true).clicked() {
                                    *open = false;
                                }
                                if parchment_button(ui, "Reset", vec2(74.0, 28.0), false)
                                    .on_hover_text("Reset all element positions and individual sizes for this combat mode.")
                                    .clicked()
                                {
                                    reset_active_layout(hud, *mode);
                                    manual_change = true;
                                }
                                if parchment_button(ui, copy_label, vec2(114.0, 28.0), false)
                                    .on_hover_text(format!(
                                        "Copy shared HUD positions, visibility, and sizes from {} to {}.",
                                        mode.name(),
                                        copy_target.name()
                                    ))
                                    .clicked()
                                {
                                    hud.copy_profile(*mode, copy_target);
                                }
                            });
                        });
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                            draw_top_left(ui, hud, mode, &mut state);
                            if parchment_button(ui, copy_label, vec2(106.0, 24.0), false).clicked() {
                                hud.copy_profile(*mode, copy_target);
                            }
                            if parchment_button(ui, "Reset", vec2(68.0, 24.0), false).clicked() {
                                reset_active_layout(hud, *mode);
                                manual_change = true;
                            }
                            if parchment_button(ui, "← Done", vec2(78.0, 24.0), true).clicked() {
                                *open = false;
                            }
                        });
                    }

                    ui.add_space(7.0);

                    // 3. Framed 16:9 Interactive Preview Canvas.
                    let canvas_lead = ((inner_w - canvas_w) * 0.5).max(0.0);
                    let mut canvas_rect = Rect::NOTHING;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        if canvas_lead > 0.5 {
                            ui.add_space(canvas_lead);
                        }
                        let (rect, _) = ui.allocate_exact_size(vec2(canvas_w, canvas_h), Sense::hover());
                        canvas_rect = rect;
                    });

                    let cur_mode = *mode;
                    draw_interactive_canvas(ui, canvas_rect, hud, cur_mode, &mut state, &mut manual_change);

                    // 4. Subtle parchment rule separating canvas from bottom controls.
                    ui.add_space(8.0);
                    let (rule_rect, _) = ui.allocate_exact_size(vec2(inner_w, 2.0), Sense::hover());
                    ui.painter().line_segment(
                        [
                            pos2(rule_rect.min.x + 4.0, rule_rect.center().y),
                            pos2(rule_rect.max.x - 4.0, rule_rect.center().y),
                        ],
                        Stroke::new(1.0, PAPER_SHADOW),
                    );
                    ui.add_space(7.0);

                    // 5. Visibility Toggle Pills Row (`ELEMENTS` slanted plate + split-action pills).
                    let toggle_list = EditorWidget::toggle_order(cur_mode);
                    if !narrow {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            plate_inline(ui, "ELEMENTS");
                            ui.add_space(1.0);
                            let count = toggle_list.len() as f32;
                            let gap = 4.0_f32;
                            let remaining = (ui.available_width() - (count - 1.0) * gap).max(280.0);
                            // Measure each pill's label so longer names ("Power Name", "Portraits")
                            // get proportional room instead of clipping at a uniform narrow width.
                            let min_widths: Vec<f32> = toggle_list
                                .iter()
                                .map(|&w| {
                                    let text_w = ui
                                        .painter()
                                        .layout_no_wrap(
                                            w.label_for(cur_mode).to_owned(),
                                            FontId::proportional(11.0),
                                            INK,
                                        )
                                        .size()
                                        .x;
                                    (24.0 + 11.0 + text_w).clamp(56.0, 128.0)
                                })
                                .collect();
                            let sum_min: f32 = min_widths.iter().sum::<f32>().max(1.0);
                            let extra_each = ((remaining - sum_min) / count).max(0.0);
                            let scale_down = if sum_min > remaining { remaining / sum_min } else { 1.0 };
                            ui.spacing_mut().item_spacing.x = gap;
                            for (&widget, min_w) in toggle_list.iter().zip(min_widths) {
                                let pill_w = (min_w * scale_down + extra_each).clamp(52.0, 132.0);
                                render_element_pill(
                                    ui,
                                    widget,
                                    hud,
                                    cur_mode,
                                    &mut state,
                                    &mut manual_change,
                                    vec2(pill_w, 25.0),
                                );
                            }
                        });
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
                            plate_inline(ui, "ELEMENTS");
                            for &widget in toggle_list {
                                render_element_pill(
                                    ui,
                                    widget,
                                    hud,
                                    cur_mode,
                                    &mut state,
                                    &mut manual_change,
                                    vec2(106.0, 26.0),
                                );
                            }
                        });
                    }

                    ui.add_space(7.0);

                    // 6. Selected Element Inspector Strip (Name + Show + Per-Element Size slider + Position + Reset Element).
                    let sel = state.selected.unwrap_or(EditorWidget::Counters);
                    let sel_label = sel.label_for(cur_mode);
                    let sel_pos = sel.position_readout_in(hud, cur_mode);
                    let sel_range = sel.scale_range();
                    let sel_slider_label = if sel == EditorWidget::Subtitles {
                        "Text scale"
                    } else {
                        "Size"
                    };
                    let sel_hint = format!(
                        "Individual size for {} ({:.0}%–{:.0}%). You can also drag any corner handle on the canvas or press + / -.",
                        sel_label,
                        *sel_range.start() * 100.0,
                        *sel_range.end() * 100.0,
                    );
                    let sel_opacity_hint = element_opacity_hint(sel_label);
                    egui::Frame::new()
                        .fill(PAPER_LINE)
                        .stroke(Stroke::new(1.1, PAPER_SHADOW))
                        .corner_radius(6)
                        .inner_margin(Margin::symmetric(10, 5))
                        .show(ui, |ui| {
                            ui.set_width((inner_w - 20.0).max(200.0));
                            if !narrow {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 10.0;
                                    plate_inline(ui, &sel_label.to_uppercase());
                                    let mut show = sel.is_visible_in(hud, cur_mode);
                                    if ui.checkbox(&mut show, "Show").changed() {
                                        sel.set_visible_in(hud, cur_mode, show);
                                        manual_change = true;
                                    }
                                    let right_reserve = if sel == EditorWidget::Subtitles { 280.0 } else { 235.0 };
                                    let has_opacity = sel.opacity_mut_in(hud, cur_mode).is_some();
                                    let slider_col_w = if has_opacity {
                                        ((ui.available_width() - right_reserve - 10.0) * 0.5).clamp(150.0, 240.0)
                                    } else {
                                        (ui.available_width() - right_reserve).clamp(168.0, 290.0)
                                    };
                                    if let Some(scale_mut) = sel.scale_mut_in(hud, cur_mode) {
                                        if hud_slider_control(
                                            ui,
                                            sel_slider_label,
                                            scale_mut,
                                            sel_range.clone(),
                                            &sel_hint,
                                            slider_col_w,
                                        ) {
                                            manual_change = true;
                                        }
                                    }
                                    if let Some(opacity) = sel.opacity_mut_in(hud, cur_mode) {
                                        if hud_slider_control(
                                            ui,
                                            "Opacity",
                                            opacity,
                                            HudSettings::ELEMENT_OPACITY_MIN..=HudSettings::ELEMENT_OPACITY_MAX,
                                            &sel_opacity_hint,
                                            slider_col_w,
                                        ) {
                                            manual_change = true;
                                        }
                                    }
                                    if sel == EditorWidget::Subtitles {
                                        let off = match cur_mode {
                                            HudCombatMode::Ground => &mut hud.subtitle_offset,
                                            HudCombatMode::Air => &mut hud.air.subtitle_offset,
                                        };
                                        ui.spacing_mut().item_spacing.x = 5.0;
                                        ui.label(RichText::new("X").small().color(MUTED_INK));
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut off[0])
                                                    .speed(1.0)
                                                    .range(
                                                        HudSettings::SUBTITLE_OFFSET_X_MIN
                                                            ..=HudSettings::SUBTITLE_OFFSET_X_MAX,
                                                    )
                                                    .max_decimals(0),
                                            )
                                            .on_hover_text("Horizontal subtitle offset in top-screen pixels (0 = centered).")
                                            .changed()
                                        {
                                            manual_change = true;
                                        }
                                        ui.label(RichText::new("Y").small().color(MUTED_INK));
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut off[1])
                                                    .speed(1.0)
                                                    .range(
                                                        HudSettings::SUBTITLE_OFFSET_Y_MIN
                                                            ..=HudSettings::SUBTITLE_OFFSET_Y_MAX,
                                                    )
                                                    .max_decimals(0),
                                            )
                                            .on_hover_text("Vertical subtitle offset in top-screen pixels (negative lifts up).")
                                            .changed()
                                        {
                                            manual_change = true;
                                        }
                                    } else if sel == EditorWidget::PowerLabel && cur_mode == HudCombatMode::Ground {
                                        egui::ComboBox::from_id_salt("hud_ed_pl_mode")
                                            .width(96.0)
                                            .selected_text(hud.power_label.name())
                                            .show_ui(ui, |ui| {
                                                for pl_mode in HudPowerLabel::ALL {
                                                    if ui
                                                        .selectable_value(&mut hud.power_label, pl_mode, pl_mode.name())
                                                        .changed()
                                                    {
                                                        manual_change = true;
                                                    }
                                                }
                                            });
                                        if hud.power_label == HudPowerLabel::Bottom {
                                            ui.spacing_mut().item_spacing.x = 5.0;
                                            ui.label(RichText::new("X").small().color(MUTED_INK));
                                            if ui
                                                .add(
                                                    egui::DragValue::new(&mut hud.power_label_offset[0])
                                                        .speed(1.0)
                                                        .range(
                                                            HudSettings::POWER_LABEL_OFFSET_X_MIN
                                                                ..=HudSettings::POWER_LABEL_OFFSET_X_MAX,
                                                        )
                                                        .max_decimals(0),
                                                )
                                                .on_hover_text("Horizontal power-name offset in top-screen pixels (0 = centered).")
                                                .changed()
                                            {
                                                manual_change = true;
                                            }
                                            ui.label(RichText::new("Y").small().color(MUTED_INK));
                                            if ui
                                                .add(
                                                    egui::DragValue::new(&mut hud.power_label_offset[1])
                                                        .speed(1.0)
                                                        .range(
                                                            HudSettings::POWER_LABEL_OFFSET_Y_MIN
                                                                ..=HudSettings::POWER_LABEL_OFFSET_Y_MAX,
                                                        )
                                                        .max_decimals(0),
                                                )
                                                .on_hover_text("Vertical power-name offset in top-screen pixels (negative lifts up).")
                                                .changed()
                                            {
                                                manual_change = true;
                                            }
                                        } else {
                                            ui.label(RichText::new(&sel_pos).small().color(MUTED_INK));
                                        }
                                        if draw_text_color_picker(ui, "hud_ed_pl_col", &mut hud.power_label_color, true) {
                                            manual_change = true;
                                        }
                                    } else {
                                        ui.label(RichText::new(&sel_pos).small().color(MUTED_INK));
                                    }
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if parchment_button(ui, "Reset Element", vec2(104.0, 24.0), false)
                                            .on_hover_text(
                                                "Reset this element's size, color, and opacity to default and position to Default (shortcut: R).",
                                            )
                                            .clicked()
                                        {
                                            sel.reset_element_in(hud, cur_mode);
                                            manual_change = true;
                                        }
                                    });
                                });
                                if sel == EditorWidget::Subtitles {
                                    let sub_col = match cur_mode {
                                        HudCombatMode::Ground => &mut hud.subtitle_color,
                                        HudCombatMode::Air => &mut hud.air.subtitle_color,
                                    };
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        ui.label(RichText::new("Text color").small().color(MUTED_INK));
                                        if draw_text_color_picker(ui, "hud_ed_sub_col", sub_col, true) {
                                            manual_change = true;
                                        }
                                    });
                                }
                            } else {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                                    plate_inline(ui, &sel_label.to_uppercase());
                                    let mut show = sel.is_visible_in(hud, cur_mode);
                                    if ui.checkbox(&mut show, "Show").changed() {
                                        sel.set_visible_in(hud, cur_mode, show);
                                        manual_change = true;
                                    }
                                    if let Some(scale_mut) = sel.scale_mut_in(hud, cur_mode) {
                                        if hud_slider_control(
                                            ui,
                                            sel_slider_label,
                                            scale_mut,
                                            sel_range.clone(),
                                            &sel_hint,
                                            (inner_w - 30.0).max(160.0),
                                        ) {
                                            manual_change = true;
                                        }
                                    }
                                    if let Some(opacity) = sel.opacity_mut_in(hud, cur_mode) {
                                        if hud_slider_control(
                                            ui,
                                            "Opacity",
                                            opacity,
                                            HudSettings::ELEMENT_OPACITY_MIN..=HudSettings::ELEMENT_OPACITY_MAX,
                                            &sel_opacity_hint,
                                            (inner_w - 30.0).max(160.0),
                                        ) {
                                            manual_change = true;
                                        }
                                    }
                                    if sel == EditorWidget::Subtitles {
                                        let (off, color) = match cur_mode {
                                            HudCombatMode::Ground => (&mut hud.subtitle_offset, &mut hud.subtitle_color),
                                            HudCombatMode::Air => (&mut hud.air.subtitle_offset, &mut hud.air.subtitle_color),
                                        };
                                        ui.label(RichText::new("X").small().color(MUTED_INK));
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut off[0])
                                                    .speed(1.0)
                                                    .range(
                                                        HudSettings::SUBTITLE_OFFSET_X_MIN
                                                            ..=HudSettings::SUBTITLE_OFFSET_X_MAX,
                                                    )
                                                    .max_decimals(0),
                                            )
                                            .changed()
                                        {
                                            manual_change = true;
                                        }
                                        ui.label(RichText::new("Y").small().color(MUTED_INK));
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut off[1])
                                                    .speed(1.0)
                                                    .range(
                                                        HudSettings::SUBTITLE_OFFSET_Y_MIN
                                                            ..=HudSettings::SUBTITLE_OFFSET_Y_MAX,
                                                    )
                                                    .max_decimals(0),
                                            )
                                            .changed()
                                        {
                                            manual_change = true;
                                        }
                                        if draw_text_color_picker(ui, "hud_ed_sub_col_narrow", color, true) {
                                            manual_change = true;
                                        }
                                    } else if sel == EditorWidget::PowerLabel && cur_mode == HudCombatMode::Ground {
                                        egui::ComboBox::from_id_salt("hud_ed_pl_mode_narrow")
                                            .width(96.0)
                                            .selected_text(hud.power_label.name())
                                            .show_ui(ui, |ui| {
                                                for pl_mode in HudPowerLabel::ALL {
                                                    if ui
                                                        .selectable_value(&mut hud.power_label, pl_mode, pl_mode.name())
                                                        .changed()
                                                    {
                                                        manual_change = true;
                                                    }
                                                }
                                            });
                                        if hud.power_label == HudPowerLabel::Bottom {
                                            ui.label(RichText::new("X").small().color(MUTED_INK));
                                            if ui
                                                .add(
                                                    egui::DragValue::new(&mut hud.power_label_offset[0])
                                                        .speed(1.0)
                                                        .range(
                                                            HudSettings::POWER_LABEL_OFFSET_X_MIN
                                                                ..=HudSettings::POWER_LABEL_OFFSET_X_MAX,
                                                        )
                                                        .max_decimals(0),
                                                )
                                                .changed()
                                            {
                                                manual_change = true;
                                            }
                                            ui.label(RichText::new("Y").small().color(MUTED_INK));
                                            if ui
                                                .add(
                                                    egui::DragValue::new(&mut hud.power_label_offset[1])
                                                        .speed(1.0)
                                                        .range(
                                                            HudSettings::POWER_LABEL_OFFSET_Y_MIN
                                                                ..=HudSettings::POWER_LABEL_OFFSET_Y_MAX,
                                                        )
                                                        .max_decimals(0),
                                                )
                                                .changed()
                                            {
                                                manual_change = true;
                                            }
                                        } else {
                                            ui.label(RichText::new(&sel_pos).small().color(MUTED_INK));
                                        }
                                        if draw_text_color_picker(ui, "hud_ed_pl_col_narrow", &mut hud.power_label_color, true) {
                                            manual_change = true;
                                        }
                                    } else {
                                        ui.label(RichText::new(&sel_pos).small().color(MUTED_INK));
                                    }
                                    if parchment_button(ui, "Reset Element", vec2(104.0, 24.0), false).clicked() {
                                        sel.reset_element_in(hud, cur_mode);
                                        manual_change = true;
                                    }
                                });
                            }
                        });

                    ui.add_space(7.0);

                    // 7. Global Profile Sizing & Opacity Strip (Master Scale, Opacity, Condensed Pickups).
                    let (master_scale_mut, opacity_mut, show_items, condensed_mut) = match cur_mode {
                        HudCombatMode::Ground => (
                            &mut hud.hud_scale,
                            &mut hud.hud_opacity,
                            hud.show_item_cards,
                            &mut hud.item_card_condensed,
                        ),
                        HudCombatMode::Air => (
                            &mut hud.air.hud_scale,
                            &mut hud.air.hud_opacity,
                            hud.air.show_item_cards,
                            &mut hud.air.item_card_condensed,
                        ),
                    };
                    if !narrow {
                        let col_gap = 20.0_f32;
                        let right_extra = 164.0_f32;
                        let col_w = ((inner_w - col_gap - right_extra) / 2.0).max(170.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = col_gap;
                            if hud_slider_control(
                                ui,
                                "Master scale",
                                master_scale_mut,
                                HudSettings::HUD_SCALE_MIN..=HudSettings::HUD_SCALE_MAX,
                                "Global multiplier applied on top of individual element sizes (60%–140%).",
                                col_w,
                            ) {
                                manual_change = true;
                            }
                            if hud_slider_control(
                                ui,
                                "HUD opacity",
                                opacity_mut,
                                HudSettings::HUD_OPACITY_MIN..=HudSettings::HUD_OPACITY_MAX,
                                "Transparency of battle HUD islands and power label (30%–100%).",
                                col_w,
                            ) {
                                manual_change = true;
                            }
                            ui.add_enabled_ui(show_items, |ui| {
                                if ui
                                    .checkbox(condensed_mut, "Condensed pickups")
                                    .on_hover_text("Show only the compact picked-up weapon/item icon on the right edge.")
                                    .changed()
                                {
                                    manual_change = true;
                                }
                            });
                        });
                    } else {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            if hud_slider_control(
                                ui,
                                "Master scale",
                                master_scale_mut,
                                HudSettings::HUD_SCALE_MIN..=HudSettings::HUD_SCALE_MAX,
                                "Global HUD size multiplier.",
                                inner_w,
                            ) {
                                manual_change = true;
                            }
                            if hud_slider_control(
                                ui,
                                "HUD opacity",
                                opacity_mut,
                                HudSettings::HUD_OPACITY_MIN..=HudSettings::HUD_OPACITY_MAX,
                                "Transparency of battle HUD islands.",
                                inner_w,
                            ) {
                                manual_change = true;
                            }
                            ui.add_enabled_ui(show_items, |ui| {
                                if ui.checkbox(condensed_mut, "Condensed pickups").changed() {
                                    manual_change = true;
                                }
                            });
                        });
                    }
                };

                if narrow {
                    let scroll_h = (max_card_h - 118.0).max(160.0);
                    egui::ScrollArea::vertical()
                        .id_salt("kiu_hud_ed_narrow_scroll")
                        .max_height(scroll_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.set_width((inner_w - 8.0).max(200.0));
                            draw_body(ui);
                        });
                } else {
                    draw_body(ui);
                }
            }

            ui.add_space(if wide_compact { 6.0 } else { 9.0 });

            // 8. Authentic KIU dark-brown footer strip flush with the parchment card bottom.
            let footer_text = if wide_compact {
                "Drag elements to move  ·  Drag corners to resize  ·  Tap ✓ show/hide  ·  Tap name select"
            } else if narrow {
                "Drag move · Drag corners resize · ✓ show/hide · Tap name select"
            } else {
                "Drag elements to move  ·  Drag corners to resize  ·  ✓ show/hide  ·  Click name select  ·  R reset  ·  Esc done"
            };
            footer(ui, footer_text, vis);

            // 9. Decorative black corner vines matching the unified KIU Settings card.
            let edge = ui.min_rect().expand(MARGIN as f32);
            let vine_painter = ui.painter().with_clip_rect(ctx.content_rect());
            vine(&vine_painter, edge.min + vec2(7.0, 7.0), vec2(1.0, 0.0), vec2(0.0, 1.0), 36.0);
            vine(&vine_painter, pos2(edge.max.x - 7.0, edge.min.y + 7.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), 36.0);
        });

    if manual_change {
        hud.sync_preset_for(*mode);
    }
    ctx.data_mut(|d| d.insert_temp(state_id, state));
}

fn draw_preview_portrait(painter: &egui::Painter, c: &HudPreviewCanvas, x: f32, y: f32, w: f32, h: f32, right_side: bool) {
    let rect = c.box_rect(x, y, w, h);
    let r = c.u(4.0).clamp(1.5, 6.0) as u8;
    // Soft translucent backdrop that fades smoothly near the top edge (matching `faded_top`).
    let lower_rect = c.box_rect(x, y + h * 0.22, w, h * 0.78);
    let upper_rect = c.box_rect(x, y, w, h * 0.24);
    let bg_rgb = if right_side { (28, 72, 62) } else { (34, 58, 108) };
    painter.rect_filled(lower_rect, CornerRadius { nw: 0, ne: 0, sw: 0, se: 0 }, Color32::from_rgba_unmultiplied(bg_rgb.0, bg_rgb.1, bg_rgb.2, 168));
    painter.rect_filled(upper_rect, CornerRadius { nw: r, ne: r, sw: 0, se: 0 }, Color32::from_rgba_unmultiplied(bg_rgb.0, bg_rgb.1, bg_rgb.2, 74));

    // Character silhouette (Pit on left, Palutena on right).
    let cx = x + w * 0.5;
    let head_cy = y + h * 0.36;
    let head_r = w.min(h) * 0.20;

    if !right_side {
        // Pit: feathered angel wing + white/gold tunic + chestnut hair + gold laurel band.
        let wing_col = Color32::from_rgba_unmultiplied(248, 250, 255, 220);
        painter.add(Shape::convex_polygon(
            vec![
                c.pt(x + w * 0.12, y + h * 0.84),
                c.pt(x + w * 0.04, y + h * 0.38),
                c.pt(x + w * 0.30, y + h * 0.56),
            ],
            wing_col,
            Stroke::new(c.u(0.7).max(0.5), Color32::from_rgba_unmultiplied(145, 170, 204, 190)),
        ));
        // Shoulders & scarf
        painter.rect_filled(
            c.box_rect(x + w * 0.18, y + h * 0.58, w * 0.64, h * 0.42),
            CornerRadius { nw: r, ne: r, sw: 0, se: 0 },
            Color32::from_rgba_unmultiplied(244, 242, 236, 235),
        );
        painter.rect_filled(
            c.box_rect(x + w * 0.28, y + h * 0.58, w * 0.44, h * 0.12),
            CornerRadius::same(2),
            Color32::from_rgba_unmultiplied(64, 152, 236, 235),
        );
        // Hair + head + gold laurel
        painter.circle_filled(c.pt(cx, head_cy), c.u(head_r * 1.15), Color32::from_rgba_unmultiplied(112, 68, 42, 245));
        painter.circle_filled(c.pt(cx, head_cy + h * 0.04), c.u(head_r * 0.86), Color32::from_rgba_unmultiplied(252, 220, 194, 248));
        painter.line_segment(
            [c.pt(cx - head_r * 0.9, head_cy - head_r * 0.35), c.pt(cx + head_r * 0.9, head_cy - head_r * 0.35)],
            Stroke::new(c.u(2.1).max(1.2), Color32::from_rgb(242, 198, 62)),
        );
    } else {
        // Palutena: golden halo + flowing emerald hair + goddess robe.
        painter.circle_stroke(
            c.pt(cx, head_cy - head_r * 0.15),
            c.u(head_r * 1.55),
            Stroke::new(c.u(1.4).max(0.9), Color32::from_rgba_unmultiplied(250, 214, 96, 210)),
        );
        // Flowing emerald hair backdrop
        painter.rect_filled(
            c.box_rect(x + w * 0.18, y + h * 0.24, w * 0.64, h * 0.72),
            CornerRadius { nw: r * 2, ne: r * 2, sw: 0, se: 0 },
            Color32::from_rgba_unmultiplied(44, 168, 118, 242),
        );
        // White & gold robe shoulders
        painter.rect_filled(
            c.box_rect(x + w * 0.22, y + h * 0.60, w * 0.56, h * 0.40),
            CornerRadius { nw: r, ne: r, sw: 0, se: 0 },
            Color32::from_rgba_unmultiplied(250, 248, 242, 238),
        );
        painter.rect_filled(
            c.box_rect(x + w * 0.30, y + h * 0.60, w * 0.40, h * 0.09),
            CornerRadius::same(1),
            Color32::from_rgba_unmultiplied(238, 190, 62, 238),
        );
        // Face + golden tiara
        painter.circle_filled(c.pt(cx, head_cy + h * 0.03), c.u(head_r * 0.84), Color32::from_rgba_unmultiplied(254, 228, 206, 248));
        painter.add(Shape::convex_polygon(
            vec![
                c.pt(cx - head_r * 0.7, head_cy - head_r * 0.45),
                c.pt(cx, head_cy - head_r * 1.05),
                c.pt(cx + head_r * 0.7, head_cy - head_r * 0.45),
            ],
            Color32::from_rgb(246, 202, 72),
            Stroke::NONE,
        ));
    }

    // Subtle portrait frame + tiny character tag along bottom edge.
    let tag_h = (h * 0.18).clamp(8.0, 14.0);
    let tag_rect = c.box_rect(x, y + h - tag_h, w, tag_h);
    painter.rect_filled(tag_rect, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(16, 22, 34, 175));
    let font_sz = c.u((tag_h * 0.66).clamp(5.5, 9.0)).max(6.5);
    painter.text(
        tag_rect.center(),
        Align2::CENTER_CENTER,
        if right_side { "PALUTENA" } else { "PIT" },
        FontId::proportional(font_sz),
        Color32::from_rgb(248, 236, 204),
    );
    painter.rect_stroke(
        rect,
        CornerRadius { nw: r, ne: r, sw: 0, se: 0 },
        Stroke::new(c.u(1.0).max(0.8), Color32::from_rgba_unmultiplied(245, 212, 118, 155)),
        StrokeKind::Inside,
    );
}

fn draw_preview_health(painter: &egui::Painter, c: &HudPreviewCanvas, x: f32, y: f32, w: f32, h: f32) {
    // Wing emblem on left + obsidian/gold beveled bar scaled proportionally to `[x, y, w, h]`.
    let wing_w = w * 0.14;
    let bar_x = x + wing_w * 0.85;
    let bar_w = (w - wing_w * 0.85).max(8.0);
    let bar_h = h * 0.56;
    let bar_y = y + (h - bar_h) * 0.5;
    let bar_outer = c.box_rect(bar_x, bar_y, bar_w, bar_h);
    let pad = (bar_h * 0.16).max(1.0);
    let fill_w = ((bar_w - 2.0 * pad) * 0.82).max(2.0);
    let bar_fill = c.box_rect(bar_x + pad, bar_y + pad, fill_w, (bar_h - 2.0 * pad).max(1.5));
    let bar_hi = c.box_rect(bar_x + pad, bar_y + pad, fill_w, ((bar_h - 2.0 * pad) * 0.36).max(1.0));

    // Golden angel wing crest on left of bar.
    painter.add(Shape::convex_polygon(
        vec![
            c.pt(x, y + h * 0.48),
            c.pt(x + wing_w * 0.55, y + h * 0.08),
            c.pt(x + wing_w * 1.10, y + h * 0.36),
            c.pt(x + wing_w * 0.65, y + h * 0.90),
        ],
        Color32::from_rgb(246, 202, 74),
        Stroke::new(c.u(0.9).max(0.7), Color32::from_rgb(92, 56, 12)),
    ));
    painter.add(Shape::convex_polygon(
        vec![
            c.pt(x + wing_w * 0.22, y + h * 0.46),
            c.pt(x + wing_w * 0.58, y + h * 0.22),
            c.pt(x + wing_w * 0.88, y + h * 0.40),
            c.pt(x + wing_w * 0.60, y + h * 0.72),
        ],
        Color32::from_rgb(255, 246, 206),
        Stroke::NONE,
    ));

    // HP bar housing + emerald fill.
    let rr = c.u((bar_h * 0.26).clamp(1.5, 4.0)) as u8;
    painter.rect_filled(bar_outer, CornerRadius::same(rr), Color32::from_rgba_unmultiplied(18, 24, 30, 224));
    painter.rect_filled(bar_fill, CornerRadius::same(rr.saturating_sub(1)), Color32::from_rgb(66, 208, 86));
    painter.rect_filled(bar_hi, CornerRadius::same(1), Color32::from_rgba_unmultiplied(188, 255, 168, 170));
    painter.rect_stroke(
        bar_outer,
        CornerRadius::same(rr),
        Stroke::new(c.u(1.1).max(0.8), Color32::from_rgb(242, 204, 88)),
        StrokeKind::Inside,
    );
}

fn draw_preview_score(painter: &egui::Painter, c: &HudPreviewCanvas, x: f32, y: f32, w: f32, h: f32) {
    let rect = c.box_rect(x, y, w, h);
    let rr = c.u((h * 0.20).clamp(2.0, 4.5)) as u8;
    painter.rect_filled(rect, CornerRadius::same(rr), Color32::from_rgba_unmultiplied(20, 24, 34, 195));
    painter.rect_stroke(
        rect,
        CornerRadius::same(rr),
        Stroke::new(c.u(1.0).max(0.8), Color32::from_rgb(238, 194, 72)),
        StrokeKind::Inside,
    );
    painter.text(
        c.pt(x + w * 0.06, y + h * 0.50),
        Align2::LEFT_CENTER,
        "SCORE",
        FontId::proportional(c.u((h * 0.36).clamp(4.5, 11.0)).max(5.5)),
        Color32::from_rgb(248, 206, 86),
    );
    painter.text(
        c.pt(x + w * 0.94, y + h * 0.50),
        Align2::RIGHT_CENTER,
        "12,400",
        FontId::proportional(c.u((h * 0.46).clamp(5.5, 13.5)).max(6.5)),
        Color32::WHITE,
    );
}

fn draw_preview_counters(painter: &egui::Painter, c: &HudPreviewCanvas, x: f32, y: f32, w: f32, h: f32, op: f32) {
    // Frosted translucent cream-lavender plaque matching KIU's in-game Counters widget.
    let plaque_rect = c.box_rect(x + w * 0.24, y, w * 0.76, h);
    let plaque_rr = c.u((h * 0.26).clamp(2.0, 7.0)) as u8;
    painter.rect_filled(plaque_rect, CornerRadius::same(plaque_rr), rgba_mul(246, 240, 254, 188, op));
    painter.rect_stroke(
        plaque_rect,
        CornerRadius::same(plaque_rr),
        Stroke::new(c.u(0.75).max(0.6), rgba_mul(255, 252, 255, 210, op)),
        StrokeKind::Inside,
    );

    // Top-left purple Intensity pill badge (`5.0`).
    let pill_rect = c.box_rect(x, y + h * 0.08, w * 0.28, h * 0.40);
    let pill_rr = c.u((h * 0.14).clamp(1.5, 4.0)) as u8;
    painter.rect_filled(pill_rect, CornerRadius::same(pill_rr), rgba_mul(76, 56, 118, 242, op));
    painter.rect_stroke(
        pill_rect,
        CornerRadius::same(pill_rr),
        Stroke::new(c.u(0.7).max(0.55), rgba_mul(234, 226, 250, 215, op)),
        StrokeKind::Inside,
    );

    let pill_font = FontId::proportional(c.u((h * 0.24).clamp(4.5, 8.5)).max(5.0));
    painter.text(
        c.pt(x + w * 0.14, y + h * 0.28),
        Align2::CENTER_CENTER,
        "5.0",
        pill_font,
        rgba_mul(255, 255, 255, 248, op),
    );

    let font = FontId::proportional(c.u((h * 0.27).clamp(5.0, 9.5)).max(5.5));
    let cy_top = y + h * 0.28;
    let cy_bot = y + h * 0.72;

    // Row 1: Purple Fiend's Cauldron + dark indigo-plum count (`2440`).
    painter.circle_filled(c.pt(x + w * 0.39, cy_top), c.u((h * 0.13).max(2.0)), rgba_mul(104, 72, 152, 235, op));
    painter.text(c.pt(x + w * 0.56, cy_top), Align2::LEFT_CENTER, "2440", font.clone(), rgba_mul(66, 50, 94, 245, op));

    // Row 2: Red Heart Pouch + crimson hearts (`12500`).
    painter.circle_filled(c.pt(x + w * 0.39, cy_bot), c.u((h * 0.13).max(2.0)), rgba_mul(186, 46, 54, 240, op));
    painter.text(c.pt(x + w * 0.53, cy_bot), Align2::LEFT_CENTER, "12500", font, rgba_mul(170, 42, 46, 245, op));
}

fn draw_preview_powers(painter: &egui::Painter, c: &HudPreviewCanvas, x: f32, y: f32, w: f32, h: f32, op: f32) {
    let rect = c.box_rect(x, y, w, h);
    let rr = c.u((h * 0.28).clamp(2.0, 6.0)) as u8;
    painter.rect_filled(rect, CornerRadius::same(rr), rgba_mul(24, 32, 48, 198, op));
    painter.rect_stroke(
        rect,
        CornerRadius::same(rr),
        Stroke::new(c.u(1.0).max(0.75), rgba_mul(232, 214, 168, 200, op)),
        StrokeKind::Inside,
    );

    let orb_colors = [
        (244, 172, 46),
        (78, 176, 246),
        (74, 240, 222), // active power
        (232, 74, 86),
        (166, 114, 246),
    ];
    let cy = y + h * 0.5;
    let base_r = (h * 0.30).min(w / 13.0);
    for (i, &(r, g, b)) in orb_colors.iter().enumerate() {
        let cx = x + w * (0.13 + i as f32 * 0.185);
        let selected = i == 2;
        let rad = c.u(if selected { base_r * 1.22 } else { base_r }).max(2.2);
        painter.circle_filled(c.pt(cx, cy), rad, rgba_mul(r, g, b, 240, op));
        if selected {
            painter.circle_stroke(
                c.pt(cx, cy),
                rad + c.u(1.2).max(0.8),
                Stroke::new(c.u(1.3).max(0.9), rgba_mul(255, 244, 164, 255, op)),
            );
        } else {
            painter.circle_stroke(
                c.pt(cx, cy),
                rad,
                Stroke::new(c.u(0.7).max(0.6), rgba_mul(255, 255, 255, 165, op)),
            );
        }
    }
}

fn draw_preview_power_bubble(
    painter: &egui::Painter,
    c: &HudPreviewCanvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    op: f32,
    text_rgb: [u8; 3],
) {
    let rect = c.box_rect(x + w * 0.08, y, w * 0.84, h);
    let rr = c.u((h * 0.34).clamp(2.0, 5.0)) as u8;
    painter.rect_filled(rect, CornerRadius::same(rr), rgba_mul(252, 249, 242, 232, op));
    painter.rect_stroke(
        rect,
        CornerRadius::same(rr),
        Stroke::new(c.u(0.9).max(0.7), rgba_mul(36, 30, 28, 215, op)),
        StrokeKind::Inside,
    );
    // Small downward tail toward selected orb.
    let cx = x + w * 0.50;
    painter.add(Shape::convex_polygon(
        vec![c.pt(cx - 3.0, y + h - 0.5), c.pt(cx + 3.0, y + h - 0.5), c.pt(cx, y + h + 3.0)],
        rgba_mul(252, 249, 242, 232, op),
        Stroke::NONE,
    ));
    let font_sz = c.u((h * 0.54).clamp(5.2, 9.2)).max(5.8);
    let text_col = if text_rgb == zakuro_gpu::hud::DEFAULT_TEXT_COLOR {
        rgba_mul(24, 20, 18, 245, op)
    } else {
        rgba_mul(text_rgb[0], text_rgb[1], text_rgb[2], 248, op)
    };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        "Auto Reticle",
        FontId::proportional(font_sz),
        text_col,
    );
}

/// Fallback vector renderer for Kid Icarus: Uprising Air Battle Special Attack Orbs
/// when no ROM is loaded yet: two bare floating glowing blue swirling spheres plus one
/// half-charged slate/icy-white circular gauge (matching KIU's real Air Battle HUD).
fn draw_preview_air_orbs(painter: &egui::Painter, c: &HudPreviewCanvas, x: f32, y: f32, w: f32, h: f32, op: f32) {
    let cy = y + h * 0.50;
    let orb_r = (h * 0.48).min(w / 6.6);
    let r_px = c.u(orb_r).max(3.0);
    for i in 0..3 {
        let cx = x + orb_r + i as f32 * ((w - 2.0 * orb_r).max(0.0) * 0.5);
        let center = c.pt(cx, cy);
        if i < 2 {
            // Subtle drop shadow + deep sapphire-teal swirling marble sphere (`gc_00`).
            painter.circle_filled(
                pos2(center.x + r_px * 0.08, center.y + r_px * 0.10),
                r_px,
                rgba_mul(10, 20, 44, 110, op),
            );
            painter.circle_filled(center, r_px, rgba_mul(8, 72, 134, 248, op));
            painter.circle_filled(
                pos2(center.x - r_px * 0.10, center.y - r_px * 0.12),
                r_px * 0.74,
                rgba_mul(22, 138, 194, 232, op),
            );
            // Diagonal cyan energy swirl across the sphere.
            painter.line_segment(
                [
                    pos2(center.x - r_px * 0.58, center.y + r_px * 0.30),
                    pos2(center.x + r_px * 0.56, center.y - r_px * 0.34),
                ],
                Stroke::new((r_px * 0.28).max(1.2), rgba_mul(110, 224, 248, 185, op)),
            );
            painter.circle_filled(
                pos2(center.x - r_px * 0.28, center.y - r_px * 0.32),
                (r_px * 0.26).max(1.2),
                rgba_mul(225, 250, 255, 240, op),
            );
        } else {
            // Third slot: half-charged translucent slate/white circular gauge (`gm_00`).
            painter.circle_filled(center, r_px, rgba_mul(62, 74, 108, 178, op));
            let clip_half = Rect::from_min_max(
                pos2(center.x - r_px - 1.0, center.y + r_px * 0.10),
                pos2(center.x + r_px + 1.0, center.y + r_px + 1.0),
            );
            painter
                .with_clip_rect(clip_half)
                .circle_filled(center, r_px, rgba_mul(226, 238, 250, 224, op));
        }
    }
}

fn draw_preview_power_bottom_label(
    painter: &egui::Painter,
    c: &HudPreviewCanvas,
    rect_400: [f32; 4],
    op: f32,
    eff_scale: f32,
    text_rgb: [u8; 3],
) {
    let [x, y, w, h] = rect_400;
    let font = FontId::proportional(c.u((9.6 * eff_scale).clamp(5.5, 18.0)).max(6.5));
    let pos = c.pt(x + w * 0.5, y + h * 0.5);
    // Crisp dark shadow + tinted label (matching `draw_power_label_outline` in raster.rs).
    for &(dx, dy) in &[(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0), (0.0, 1.4)] {
        painter.text(
            pos + vec2(dx, dy),
            Align2::CENTER_CENTER,
            "Auto Reticle",
            font.clone(),
            rgba_mul(12, 16, 24, 215, op),
        );
    }
    painter.text(
        pos,
        Align2::CENTER_CENTER,
        "Auto Reticle",
        font,
        rgba_mul(text_rgb[0], text_rgb[1], text_rgb[2], 248, op),
    );
}

fn draw_preview_subtitles(
    painter: &egui::Painter,
    c: &HudPreviewCanvas,
    rect_400: [f32; 4],
    eff_scale: f32,
    text_rgb: [u8; 3],
) {
    let [x, y, w, h] = rect_400;
    let cx = x + w * 0.5;
    let line1_y = y + h * 0.28;
    let line2_y = y + h * 0.74;
    let font_px = c.u((11.4 * eff_scale).clamp(5.5, 24.0)).max(6.0);
    let font = FontId::proportional(font_px);
    let shadow_d = c.u((1.15 * eff_scale).clamp(0.6, 2.4)).max(0.8);
    let outline_d = (shadow_d * 0.65).max(0.6);
    let shadow_col = Color32::from_rgba_unmultiplied(8, 10, 16, 220);
    let outline_col = Color32::from_rgba_unmultiplied(12, 16, 24, 155);
    let text_col = Color32::from_rgb(text_rgb[0], text_rgb[1], text_rgb[2]);

    for (line, ly) in [
        ("Ready to take to the skies, Pit?", line1_y),
        ("Always ready, Lady Palutena!", line2_y),
    ] {
        let pos = c.pt(cx, ly);
        // Subtle 4-way halo + proportional drop shadow matching KIU's `draw_subtitle_shadow_scaled`.
        for &(ox, oy) in &[
            (-outline_d, 0.0),
            (outline_d, 0.0),
            (0.0, -outline_d),
            (0.0, outline_d),
        ] {
            painter.text(pos + vec2(ox, oy), Align2::CENTER_CENTER, line, font.clone(), outline_col);
        }
        painter.text(pos + vec2(shadow_d, shadow_d), Align2::CENTER_CENTER, line, font.clone(), shadow_col);
        painter.text(pos, Align2::CENTER_CENTER, line, font.clone(), text_col);
    }
}

fn draw_preview_buffs(painter: &egui::Painter, c: &HudPreviewCanvas, x: f32, y: f32, w: f32, h: f32, op: f32) {
    let pills = [
        (46, 186, 184, "S"),
        (220, 62, 68, "A"),
        (232, 174, 42, "D"),
    ];
    let pill_h = (h - 6.0) / 3.0;
    let rr = c.u((w * 0.30).clamp(2.0, 5.0)) as u8;
    for (i, &(r, g, b, glyph)) in pills.iter().enumerate() {
        let py = y + i as f32 * (pill_h + 3.0);
        let rect = c.box_rect(x, py, w, pill_h);
        painter.rect_filled(rect, CornerRadius::same(rr), rgba_mul(r, g, b, 218, op));
        painter.rect_stroke(
            rect,
            CornerRadius::same(rr),
            Stroke::new(c.u(0.9).max(0.7), rgba_mul(255, 250, 232, 225, op)),
            StrokeKind::Inside,
        );
        let font_sz = c.u((pill_h * 0.56).clamp(5.0, 9.0)).max(5.5);
        painter.text(rect.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(font_sz), rgba_mul(255, 255, 255, 245, op));
    }
}

fn draw_preview_item_card(painter: &egui::Painter, c: &HudPreviewCanvas, x: f32, y: f32, w: f32, h: f32, op: f32) {
    let rect = c.box_rect(x, y, w, h);
    let rr = c.u((h * 0.16).clamp(2.0, 6.0)) as u8;
    painter.rect_filled(rect, CornerRadius::same(rr), rgba_mul(228, 230, 234, 212, op));
    painter.rect_stroke(
        rect,
        CornerRadius::same(rr),
        Stroke::new(c.u(0.8).max(0.65), rgba_mul(248, 250, 255, 130, op)),
        StrokeKind::Inside,
    );

    // Bare floating diagonal golden blade icon on the left (no dark square or gold frame).
    let pad = h * 0.14;
    let icon_s = h - 2.0 * pad;
    painter.line_segment(
        [
            c.pt(x + pad + icon_s * 0.20, y + pad + icon_s * 0.80),
            c.pt(x + pad + icon_s * 0.80, y + pad + icon_s * 0.20),
        ],
        Stroke::new(c.u(2.1).max(1.3), rgba_mul(238, 198, 72, 250, op)),
    );
    painter.line_segment(
        [
            c.pt(x + pad + icon_s * 0.24, y + pad + icon_s * 0.58),
            c.pt(x + pad + icon_s * 0.42, y + pad + icon_s * 0.76),
        ],
        Stroke::new(c.u(1.4).max(0.9), rgba_mul(186, 134, 34, 240, op)),
    );

    // Item name centered vertically inside the frosted card.
    let text_x = x + pad * 2.0 + icon_s;
    let title_sz = c.u((h * 0.34).clamp(5.8, 11.5)).max(6.0);
    painter.text(
        c.pt(text_x, y + h * 0.50),
        Align2::LEFT_CENTER,
        "First Blade",
        FontId::proportional(title_sz),
        rgba_mul(168, 24, 30, 245, op),
    );
}

fn draw_preview_item_card_condensed(painter: &egui::Painter, c: &HudPreviewCanvas, x: f32, y: f32, w: f32, h: f32, op: f32) {
    // Bare floating icon-only pickup indicator (no card backing or square frame).
    let s = w.min(h);
    let pad = s * 0.10;
    let icon_s = s - 2.0 * pad;
    let ix = x + (w - icon_s) * 0.5;
    let iy = y + (h - icon_s) * 0.5;
    painter.line_segment(
        [
            c.pt(ix + icon_s * 0.20, iy + icon_s * 0.80),
            c.pt(ix + icon_s * 0.80, iy + icon_s * 0.20),
        ],
        Stroke::new(c.u(2.2).max(1.4), rgba_mul(255, 224, 110, 250, op)),
    );
    painter.line_segment(
        [
            c.pt(ix + icon_s * 0.24, iy + icon_s * 0.58),
            c.pt(ix + icon_s * 0.42, iy + icon_s * 0.76),
        ],
        Stroke::new(c.u(1.5).max(1.0), rgba_mul(224, 168, 48, 245, op)),
    );
}

fn tab_hud(
    ui: &mut Ui,
    menus: &mut Menus,
    settings: &mut Settings,
    hud_preview: &mut HudPreviewCache,
    open_hud_editor: &mut bool,
    actions: &mut Vec<Action>,
) {
    let combat_mode = &mut menus.hud_combat_mode;
    let col_w = label_col_width(ui);
    let cw = combo_width(ui);
    let avail_w = ui.available_width();
    let compact_bar = avail_w < 430.0;

    // Air Combat vs. Ground Combat profile switcher + 1-click Copy button.
    let copy_target = match *combat_mode {
        HudCombatMode::Ground => HudCombatMode::Air,
        HudCombatMode::Air => HudCombatMode::Ground,
    };
    let copy_label = match copy_target {
        HudCombatMode::Air => "Copy to Air",
        HudCombatMode::Ground => "Copy to Ground",
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        draw_hud_combat_mode_switcher(ui, combat_mode, compact_bar);
        if parchment_button(ui, copy_label, vec2(124.0, if compact_bar { 25.0 } else { 28.0 }), false)
            .on_hover_text(format!(
                "Copy shared HUD layout, toggles, and sizes from {} to {}.",
                combat_mode.name(),
                copy_target.name()
            ))
            .clicked()
        {
            settings.hud.copy_profile(*combat_mode, copy_target);
        }
    });
    ui.add_space(8.0);

    let mode = *combat_mode;

    // Live interactive 16:9 HUD preview reflecting the active combat mode & every setting in real time.
    draw_hud_preview(ui, &settings.hud, mode, hud_preview, open_hud_editor);

    let mut manual_change = false;

    // Immediate checkbox + per-element size slider + anchor list right beneath the preview.
    ui.add_space(10.0);
    plate(
        ui,
        match mode {
            HudCombatMode::Ground => "VISIBLE ELEMENTS · GROUND COMBAT",
            HudCombatMode::Air => "VISIBLE ELEMENTS · AIR COMBAT",
        },
    );
    let corner_w = (cw * 0.72).clamp(112.0, 152.0);
    let elem_slider_w = if avail_w >= 520.0 { 98.0 } else { 72.0 };

    let draw_elem_size = |ui: &mut Ui, enabled: bool, val: &mut f32, range: std::ops::RangeInclusive<f32>, hint: &str, changed: &mut bool| {
        ui.add_enabled_ui(enabled, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.spacing_mut().slider_width = elem_slider_w;
                if ui.add(egui::Slider::new(val, range).show_value(false)).on_hover_text(hint).changed() {
                    *changed = true;
                }
                ui.label(RichText::new(format!("{:.0}%", *val * 100.0)).small().strong().color(INK));
            });
        });
    };

    egui::Grid::new(("kiu_hud_elements", mode as u8))
        .num_columns(4)
        .min_col_width(120.0)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label("");
            for heading in ["Size", "Opacity", "Position"] {
                ui.label(RichText::new(heading).small().strong().color(MUTED_INK));
            }
            ui.end_row();

            let (
                show_health,
                health_scale,
                show_score,
                score_scale,
                show_portraits,
                portrait_scale,
                show_subtitles,
                subtitle_scale,
                subtitle_offset,
            ) = match mode {
                HudCombatMode::Ground => (
                    &mut settings.hud.show_health,
                    &mut settings.hud.health_scale,
                    &mut settings.hud.show_score,
                    &mut settings.hud.score_scale,
                    &mut settings.hud.show_portraits,
                    &mut settings.hud.portrait_scale,
                    &mut settings.hud.show_subtitles,
                    &mut settings.hud.subtitle_scale,
                    settings.hud.subtitle_offset,
                ),
                HudCombatMode::Air => (
                    &mut settings.hud.air.show_health,
                    &mut settings.hud.air.health_scale,
                    &mut settings.hud.air.show_score,
                    &mut settings.hud.air.score_scale,
                    &mut settings.hud.air.show_portraits,
                    &mut settings.hud.air.portrait_scale,
                    &mut settings.hud.air.show_subtitles,
                    &mut settings.hud.air.subtitle_scale,
                    settings.hud.air.subtitle_offset,
                ),
            };
            let subtitle_pos_note = if subtitle_offset[0].abs() < 0.5 && subtitle_offset[1].abs() < 0.5 {
                "Bottom-Center".to_owned()
            } else {
                format!("Offset ({:+.0}, {:+.0})", subtitle_offset[0], subtitle_offset[1])
            };
            let fixed_rows: [(&str, &str, &str, &mut bool, &mut f32, std::ops::RangeInclusive<f32>); 4] = [
                (
                    "Health bar",
                    "Show Pit's winged health bar in the top-left corner.",
                    "Top-Left (fixed)",
                    show_health,
                    health_scale,
                    HudSettings::ELEMENT_SCALE_MIN..=HudSettings::ELEMENT_SCALE_MAX,
                ),
                (
                    "Score",
                    "Show the golden SCORE readout in the top-right corner.",
                    "Top-Right (fixed)",
                    show_score,
                    score_scale,
                    HudSettings::ELEMENT_SCALE_MIN..=HudSettings::ELEMENT_SCALE_MAX,
                ),
                (
                    "Dialogue portraits",
                    "Show Pit, Palutena, and character portraits in the bottom corners during banter.",
                    "Bottom corners",
                    show_portraits,
                    portrait_scale,
                    HudSettings::PORTRAIT_SCALE_MIN..=HudSettings::PORTRAIT_SCALE_MAX,
                ),
                (
                    "Dialogue subtitles",
                    "Show and scale battle dialogue subtitle text (50%–175%). Drag freely in the HUD Layout Designer.",
                    &subtitle_pos_note,
                    show_subtitles,
                    subtitle_scale,
                    HudSettings::SUBTITLE_SCALE_MIN..=HudSettings::SUBTITLE_SCALE_MAX,
                ),
            ];
            for (label, hint, pos_note, flag, scale, range) in fixed_rows {
                if ui.checkbox(flag, label).on_hover_text(hint).changed() {
                    manual_change = true;
                }
                let enabled = *flag;
                draw_elem_size(ui, enabled, scale, range, hint, &mut manual_change);
                // Only the mirrored islands below are faded by the HUD opacity.
                ui.label("");
                ui.label(RichText::new(pos_note).small().color(MUTED_INK)).on_hover_text(hint);
                ui.end_row();
            }

            let draw_movable_row = |ui: &mut Ui,
                                    label: &str,
                                    hint: &str,
                                    id: &str,
                                    flag: &mut bool,
                                    scale: &mut f32,
                                    opacity: &mut f32,
                                    anchor: &mut HudCorner,
                                    pos: [f32; 2],
                                    changed: &mut bool| {
                if ui.checkbox(flag, label).on_hover_text(hint).changed() {
                    *changed = true;
                }
                let enabled = *flag;
                draw_elem_size(
                    ui,
                    enabled,
                    scale,
                    HudSettings::ELEMENT_SCALE_MIN..=HudSettings::ELEMENT_SCALE_MAX,
                    hint,
                    changed,
                );
                draw_elem_size(
                    ui,
                    enabled,
                    opacity,
                    HudSettings::ELEMENT_OPACITY_MIN..=HudSettings::ELEMENT_OPACITY_MAX,
                    &element_opacity_hint(label),
                    changed,
                );
                let selected_label = if *anchor == HudCorner::Custom {
                    format!("Custom ({:.0}, {:.0})", pos[0], pos[1])
                } else {
                    anchor.name().to_owned()
                };
                ui.add_enabled_ui(enabled, |ui| {
                    egui::ComboBox::from_id_salt((id, mode as u8))
                        .width(corner_w)
                        .selected_text(selected_label)
                        .show_ui(ui, |ui| {
                            for corner in HudCorner::ALL {
                                if ui.selectable_value(anchor, corner, corner.name()).changed() {
                                    *changed = true;
                                }
                            }
                        });
                })
                .response
                .on_hover_text("Corner position for this HUD element (or drag freely in the HUD Layout Designer).");
                ui.end_row();
            };

            match mode {
                HudCombatMode::Ground => {
                    let c_pos = settings.hud.counters_pos;
                    draw_movable_row(
                        ui,
                        "Battle counters",
                        "Intensity, enemies defeated, and hearts counter badge.",
                        "kiu_hud_anchor_counters",
                        &mut settings.hud.show_counters,
                        &mut settings.hud.counters_scale,
                        &mut settings.hud.counters_opacity,
                        &mut settings.hud.counters_anchor,
                        c_pos,
                        &mut manual_change,
                    );
                    let p_pos = settings.hud.powers_pos;
                    draw_movable_row(
                        ui,
                        "Power bar",
                        "Land-battle power selector bar.",
                        "kiu_hud_anchor_powers",
                        &mut settings.hud.show_powers,
                        &mut settings.hud.powers_scale,
                        &mut settings.hud.powers_opacity,
                        &mut settings.hud.powers_anchor,
                        p_pos,
                        &mut manual_change,
                    );
                    let b_pos = settings.hud.buffs_pos;
                    draw_movable_row(
                        ui,
                        "Active buff icons",
                        "Temporary status & held-item buff icons along the edge.",
                        "kiu_hud_anchor_buffs",
                        &mut settings.hud.show_buffs,
                        &mut settings.hud.buffs_scale,
                        &mut settings.hud.buffs_opacity,
                        &mut settings.hud.buffs_anchor,
                        b_pos,
                        &mut manual_change,
                    );
                    let i_pos = settings.hud.item_card_pos;
                    draw_movable_row(
                        ui,
                        "Item pickup cards",
                        "Toast cards shown when collecting weapons, powers, or items on foot.",
                        "kiu_hud_anchor_items",
                        &mut settings.hud.show_item_cards,
                        &mut settings.hud.item_card_scale,
                        &mut settings.hud.item_card_opacity,
                        &mut settings.hud.item_card_anchor,
                        i_pos,
                        &mut manual_change,
                    );
                }
                HudCombatMode::Air => {
                    let c_pos = settings.hud.air.counters_pos;
                    draw_movable_row(
                        ui,
                        "Battle counters",
                        "Intensity, enemies defeated, and hearts counter badge during flight.",
                        "kiu_hud_anchor_counters",
                        &mut settings.hud.air.show_counters,
                        &mut settings.hud.air.counters_scale,
                        &mut settings.hud.air.counters_opacity,
                        &mut settings.hud.air.counters_anchor,
                        c_pos,
                        &mut manual_change,
                    );
                    let p_pos = settings.hud.air.powers_pos;
                    draw_movable_row(
                        ui,
                        "Special orbs",
                        "Air-battle Special Attack orbs indicator.",
                        "kiu_hud_anchor_powers",
                        &mut settings.hud.air.show_powers,
                        &mut settings.hud.air.powers_scale,
                        &mut settings.hud.air.powers_opacity,
                        &mut settings.hud.air.powers_anchor,
                        p_pos,
                        &mut manual_change,
                    );
                    let i_pos = settings.hud.air.item_card_pos;
                    draw_movable_row(
                        ui,
                        "Item pickup cards",
                        "Toast cards shown when collecting items or treasures during flight.",
                        "kiu_hud_anchor_items",
                        &mut settings.hud.air.show_item_cards,
                        &mut settings.hud.air.item_card_scale,
                        &mut settings.hud.air.item_card_opacity,
                        &mut settings.hud.air.item_card_anchor,
                        i_pos,
                        &mut manual_change,
                    );
                }
            }
        });

    ui.add_space(12.0);
    plate(ui, "PRESET & GLOBAL SIZING");
    egui::Grid::new(("kiu_hud_preset", mode as u8))
        .num_columns(2)
        .min_col_width(col_w)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            let cur_preset = settings.hud.preset_for(mode);
            let reset_btn_label = match mode {
                HudCombatMode::Ground => "Reset Ground HUD",
                HudCombatMode::Air => "Reset Air HUD",
            };
            row(
                ui,
                "HUD preset",
                "Quickly switch between Full, Clean, Minimal, Off, or your own Custom layout for this combat mode. Your Custom layout is remembered while you try the others.",
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                        let preset_w = (cw - 148.0).clamp(112.0, 176.0);
                        egui::ComboBox::from_id_salt(("kiu_hud_preset_combo", mode as u8))
                            .width(preset_w)
                            .selected_text(cur_preset.name())
                            .show_ui(ui, |ui| {
                                for preset in HudPreset::ALL {
                                    if ui.selectable_label(cur_preset == preset, preset.name()).clicked() {
                                        settings.hud.apply_preset_for(mode, preset);
                                    }
                                }
                            });
                        if parchment_button(ui, reset_btn_label, vec2(138.0, 26.0), false)
                            .on_hover_text("Back to the Full preset. Your saved Custom layout is kept.")
                            .clicked()
                        {
                            settings.hud.reset_profile(mode);
                        }
                    })
                    .response
                },
            );
            row(
                ui,
                "Button prompts",
                "Dynamically replace in-game 3DS button icons (shared font & dynamic_input_textures packs) with Keyboard & Mouse, Xbox, PlayStation, or Nintendo glyphs live with zero restart.",
                |ui| {
                    egui::ComboBox::from_id_salt(("kiu_hud_button_prompts", mode as u8))
                        .width(cw)
                        .selected_text(settings.button_prompts.name())
                        .show_ui(ui, |ui| {
                            for style in ButtonPromptStyle::ALL {
                                ui.selectable_value(&mut settings.button_prompts, style, style.name());
                            }
                        })
                        .response
                },
            );
            let (master_scale, hud_opacity) = match mode {
                HudCombatMode::Ground => (&mut settings.hud.hud_scale, &mut settings.hud.hud_opacity),
                HudCombatMode::Air => (&mut settings.hud.air.hud_scale, &mut settings.hud.air.hud_opacity),
            };
            row(
                ui,
                "Master scale",
                "Global scale multiplier applied on top of individual HUD element sizes (60%–140%).",
                |ui| {
                    let resp = ui.add(
                        egui::Slider::new(master_scale, HudSettings::HUD_SCALE_MIN..=HudSettings::HUD_SCALE_MAX)
                            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                    );
                    if resp.changed() {
                        manual_change = true;
                    }
                    resp
                },
            );
            row(
                ui,
                "HUD opacity",
                "Transparency of battle HUD islands and power label (30%–100%). Each island's own Opacity above is applied on top.",
                |ui| {
                    let resp = ui.add(
                        egui::Slider::new(hud_opacity, HudSettings::HUD_OPACITY_MIN..=HudSettings::HUD_OPACITY_MAX)
                            .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                    );
                    if resp.changed() {
                        manual_change = true;
                    }
                    resp
                },
            );
            if mode == HudCombatMode::Ground {
                row(
                    ui,
                    "Power name label",
                    "Where the selected land-battle power's name appears (centered at Bottom, in a bubble Above Bar, or Off). In Bottom mode, drag Power Name anywhere in the HUD Designer.",
                    |ui| {
                        ui.add_enabled_ui(settings.hud.show_powers, |ui| {
                            egui::ComboBox::from_id_salt("kiu_hud_power_label")
                                .width(cw)
                                .selected_text(settings.hud.power_label.name())
                                .show_ui(ui, |ui| {
                                    for pl_mode in HudPowerLabel::ALL {
                                        if ui.selectable_value(&mut settings.hud.power_label, pl_mode, pl_mode.name()).changed() {
                                            manual_change = true;
                                        }
                                    }
                                });
                        })
                        .response
                    },
                );
                row(
                    ui,
                    "Power name color",
                    "Tint the scrolled power-name label text (both Bottom and Above Bar modes) with any preset swatch or custom RGB color.",
                    |ui| {
                        ui.add_enabled_ui(settings.hud.show_powers && settings.hud.power_label != HudPowerLabel::Off, |ui| {
                            if draw_text_color_picker(ui, "kiu_hud_power_label_color", &mut settings.hud.power_label_color, false) {
                                manual_change = true;
                            }
                        })
                        .response
                    },
                );
            }
            let (show_subtitles_cur, subtitle_color_mut) = match mode {
                HudCombatMode::Ground => (settings.hud.show_subtitles, &mut settings.hud.subtitle_color),
                HudCombatMode::Air => (settings.hud.air.show_subtitles, &mut settings.hud.air.subtitle_color),
            };
            row(
                ui,
                "Dialogue text color",
                "Tint battle and hub dialogue subtitles with any preset swatch or custom RGB color.",
                |ui| {
                    ui.add_enabled_ui(show_subtitles_cur, |ui| {
                        if draw_text_color_picker(
                            ui,
                            match mode {
                                HudCombatMode::Ground => "kiu_hud_subtitle_color_g",
                                HudCombatMode::Air => "kiu_hud_subtitle_color_a",
                            },
                            subtitle_color_mut,
                            false,
                        ) {
                            manual_change = true;
                        }
                    })
                    .response
                },
            );
            let (show_items, condensed_mut) = match mode {
                HudCombatMode::Ground => (settings.hud.show_item_cards, &mut settings.hud.item_card_condensed),
                HudCombatMode::Air => (settings.hud.air.show_item_cards, &mut settings.hud.air.item_card_condensed),
            };
            row(
                ui,
                "Item pickup style",
                "Show the full item/weapon/power pickup card or a compact icon-only badge beneath SCORE.",
                |ui| {
                    ui.add_enabled_ui(show_items, |ui| {
                        let selected = if *condensed_mut {
                            "Condensed (icon only)"
                        } else {
                            "Full card"
                        };
                        egui::ComboBox::from_id_salt(("kiu_hud_item_card_style", mode as u8))
                            .width(cw)
                            .selected_text(selected)
                            .show_ui(ui, |ui| {
                                if ui.selectable_value(condensed_mut, false, "Full card").changed() {
                                    manual_change = true;
                                }
                                if ui
                                    .selectable_value(condensed_mut, true, "Condensed (icon only)")
                                    .changed()
                                {
                                    manual_change = true;
                                }
                            });
                    })
                    .response
                },
            );
        });

    if manual_change {
        settings.hud.sync_preset_for(mode);
    }

    ui.add_space(10.0);
    plate(ui, "RETICLE");
    egui::Grid::new("kiu_hud_reticle")
        .num_columns(2)
        .min_col_width(col_w)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            row(ui, "Reticle size", "Scales the targeting reticle size in battle (50%–150%).", |ui| {
                ui.add(
                    egui::Slider::new(
                        &mut settings.reticle_scale,
                        kiu_common::RETICLE_SCALE_MIN..=kiu_common::RETICLE_SCALE_MAX,
                    )
                    .step_by(0.05)
                    .custom_formatter(|v, _| {
                        let pct = (v * 100.0).round();
                        if (pct - 100.0).abs() < 1.0 {
                            "100% (Default)".to_owned()
                        } else {
                            format!("{pct:.0}%")
                        }
                    }),
                )
            });
        });

    ui.add_space(6.0);
    ui.label(
        RichText::new("Air Combat and Ground Combat HUDs switch automatically in-game. Drag any element's corners in the Designer to resize.")
            .small()
            .color(MUTED_INK),
    );

    draw_preset_transfer_section(ui, menus, actions, PresetExportScope::Ui, "kiu_hud_presets");
}

fn tab_audio_window(ui: &mut Ui, menus: &mut Menus, settings: &mut Settings, actions: &mut Vec<Action>) {
    let col_w = label_col_width(ui);
    let cw = combo_width(ui);

    plate(ui, "SOUND");
    egui::Grid::new("kiu_sound")
        .num_columns(2)
        .min_col_width(col_w)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            row(ui, "Master volume", "Overall game audio volume.", |ui| {
                ui.add(
                    egui::Slider::new(&mut settings.volume, 0.0..=1.0)
                        .custom_formatter(|value, _| format!("{:.0}%", value * 100.0)),
                )
            });
            row(
                ui,
                "Voice lines volume",
                "Scales spoken character dialogue volume (0% mutes voices; up to 200% boosts them above music and SFX).",
                |ui| {
                    ui.add(
                        egui::Slider::new(&mut settings.voice_volume, 0.0..=2.0)
                            .custom_formatter(|value, _| format!("{:.0}%", value * 100.0)),
                    )
                },
            );
            row(ui, "Mute", "Silence all game audio.", |ui| ui.checkbox(&mut settings.mute, ""));
            row(
                ui,
                "Menu sound effects",
                "Play Kid Icarus: Uprising click, slider, and back sounds in the pause and settings menus (extracted from your ROM).",
                |ui| ui.checkbox(&mut settings.menu_sfx, ""),
            );

            let has_pack = menus.voice_pack.installed.is_some();
            let busy = menus.voice_pack.worker.is_busy();
            if busy {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
            }
            let voice_desc = if has_pack {
                "Switch between English voices and your imported Japanese (Undub) voice pack. Applies on Reset or next launch."
            } else {
                "Import a decrypted Undub ROM, Japanese KIU ROM, or LayerFS .zip below to enable Japanese (Undub) voices."
            };
            row(ui, "Voice language", voice_desc, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let prev = settings.voice_language;
                    let btn_w = 110.0_f32;
                    let combo_w = if menus.voice_pack.restart_needed && !busy {
                        (cw - btn_w - 8.0).max(140.0)
                    } else {
                        cw
                    };
                    ui.add_enabled_ui(has_pack && !busy, |ui| {
                        let shown = if has_pack {
                            settings.voice_language.name()
                        } else {
                            VoiceLanguage::English.name()
                        };
                        egui::ComboBox::from_id_salt("kiu_voice_lang")
                            .width(combo_w)
                            .selected_text(shown)
                            .show_ui(ui, |ui| {
                                for lang in VoiceLanguage::ALL {
                                    ui.selectable_value(&mut settings.voice_language, lang, lang.name());
                                }
                            });
                    });
                    if settings.voice_language != prev {
                        menus.voice_pack.restart_needed = true;
                    }
                    if menus.voice_pack.restart_needed && !busy {
                        if parchment_button(ui, "Apply & Reset", vec2(btn_w, 26.0), true).clicked() {
                            actions.push(Action::Reset);
                        }
                    }
                })
                .response
            });

            row(
                ui,
                "Japanese voice pack",
                "Extracts only the Japanese voice files (~220–360 MB) so you can toggle English/Japanese anytime and optionally delete the extra 1.6 GB ROM.",
                |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        ui.add_space(2.0);
                        if busy {
                            let prog = menus.voice_pack.worker.progress();
                            ui.label(RichText::new(&prog.stage).small().italics().color(INK));
                            if prog.total > 0 {
                                let frac = (prog.done as f32 / prog.total as f32).clamp(0.0, 1.0);
                                ui.add(
                                    egui::ProgressBar::new(frac)
                                        .desired_width(cw)
                                        .show_percentage(),
                                );
                            }
                        } else {
                            if let Some(meta) = &menus.voice_pack.installed {
                                ui.label(
                                    RichText::new(format!(
                                        "Installed · {} files ({}) · {}",
                                        meta.file_count,
                                        crate::voice_pack::format_size(meta.size_bytes),
                                        meta.source_kind
                                    ))
                                    .small()
                                    .strong()
                                    .color(INK),
                                );
                            } else {
                                ui.label(
                                    RichText::new("Not installed (or boot an Undub ROM directly as your primary ROM)")
                                        .small()
                                        .color(MUTED_INK),
                                );
                            }
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let remove_w = 110.0_f32;
                                let import_w = if has_pack {
                                    (cw - remove_w - 8.0).max(160.0)
                                } else {
                                    cw.min(220.0)
                                };
                                let import_lbl = if has_pack {
                                    "Re-import Undub / JP ROM..."
                                } else {
                                    "Import Undub / JP ROM..."
                                };
                                if parchment_button(ui, import_lbl, vec2(import_w, 28.0), false).clicked() {
                                    actions.push(Action::ImportVoicePack);
                                }
                                if has_pack
                                    && parchment_button(ui, "Remove", vec2(remove_w, 28.0), false).clicked()
                                {
                                    actions.push(Action::RemoveVoicePack);
                                }
                            });
                        }

                        if let Some((src_path, src_bytes)) = menus.voice_pack.pending_delete.clone() {
                            let fname = src_path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("source ROM");
                            let size_str = crate::voice_pack::format_size(src_bytes);
                            egui::Frame::new()
                                .fill(PAPER_LINE)
                                .stroke(Stroke::new(1.2, ORANGE))
                                .corner_radius(6)
                                .inner_margin(Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    let inner_w = (cw - 20.0).max(240.0);
                                    ui.set_width(inner_w);
                                    ui.label(
                                        RichText::new(format!(
                                            "Delete source ROM '{fname}' ({size_str}) to free up storage?"
                                        ))
                                        .small()
                                        .strong()
                                        .color(INK),
                                    );
                                    ui.label(
                                        RichText::new(
                                            "The Japanese voices have already been extracted into your data folder.",
                                        )
                                        .small()
                                        .color(MUTED_INK),
                                    );
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        let keep_w = 104.0_f32;
                                        let del_w = (inner_w - keep_w - 8.0).max(140.0);
                                        if parchment_button(
                                            ui,
                                            &format!("Delete ROM ({size_str})"),
                                            vec2(del_w, 26.0),
                                            true,
                                        )
                                        .clicked()
                                        {
                                            actions.push(Action::DeleteVoicePackSourceRom);
                                        }
                                        if parchment_button(ui, "Keep File", vec2(keep_w, 26.0), false)
                                            .clicked()
                                        {
                                            actions.push(Action::DismissVoicePackDeletePrompt);
                                        }
                                    });
                                });
                        }

                        if let Some((is_err, msg)) = &menus.voice_pack.notice {
                            let color = if *is_err { RED } else { INK };
                            ui.label(RichText::new(msg).small().color(color));
                        }
                    })
                    .response
                },
            );
        });

    ui.add_space(12.0);
    plate(ui, "WINDOW & OVERLAY");
    egui::Grid::new("kiu_window")
        .num_columns(2)
        .min_col_width(col_w)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            if !cfg!(target_os = "android") {
                row(ui, "Window mode", "Choose Windowed, Windowed Borderless, or Fullscreen (F11 / Alt+Enter toggles anytime).", |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let btn_w = 110.0_f32;
                        egui::ComboBox::from_id_salt("kiu_audio_window_mode")
                            .width((cw - btn_w - 8.0).max(140.0))
                            .selected_text(settings.window_mode.name())
                            .show_ui(ui, |ui| {
                                for mode in WindowMode::ALL {
                                    if ui.selectable_value(&mut settings.window_mode, mode, mode.name()).clicked() {
                                        settings.fullscreen = mode.is_fullscreen_like();
                                    }
                                }
                            });
                        let toggle_label = if settings.window_mode.is_fullscreen_like() { "Windowed" } else { "Fullscreen" };
                        if parchment_button(ui, toggle_label, vec2(btn_w, 26.0), false).clicked() {
                            actions.push(Action::Fullscreen);
                        }
                    })
                    .response
                });
            }
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
            row(
                ui,
                "Window system",
                "Wayland, or X11 through XWayland. Automatic uses Wayland, but X11 when Steam launched the game, since the Steam overlay and Steam Input controller configs only work with X11 windows. Takes effect after a restart; ZAKURO_X11=1 or 0 overrides it for one launch.",
                |ui| {
                    ui.horizontal(|ui| {
                        let mut resp = egui::ComboBox::from_id_salt("kiu_window_system")
                            .width(cw)
                            .selected_text(settings.window_system.name())
                            .show_ui(ui, |ui| {
                                for system in crate::settings::WindowSystem::ALL {
                                    ui.selectable_value(&mut settings.window_system, system, system.name());
                                }
                            })
                            .response;
                        let next = crate::window_system::decide(settings.window_system, &menus.window_session).platform;
                        if menus.window_system.is_some() && next != menus.window_system {
                            let btn = parchment_button(ui, "Restart Now", vec2(120.0, 26.0), true).on_hover_text(
                                format!(
                                    "Restarts on {}.",
                                    next.map_or("another window system", crate::window_system::Platform::name)
                                ),
                            );
                            if btn.clicked() {
                                actions.push(Action::RestartForWindowSystem);
                            }
                            resp = resp.union(btn);
                        }
                        resp
                    })
                    .inner
                },
            );
            row(ui, "Pause in background", "Pause automatically when another window takes focus (disabled in multiplayer).", |ui| {
                ui.checkbox(&mut settings.pause_unfocused, "")
            });
            if !cfg!(target_os = "android") {
                row(ui, "Recapture mouse", "Restore active mouse-aim mode when returning focus to the game window.", |ui| {
                    ui.checkbox(&mut settings.recapture_mouse, "")
                });
                row(ui, "Discord status", "Show your live chapter, battle phase (Air / Land / Vehicle), or menu activity on Discord.", |ui| {
                    ui.checkbox(&mut settings.discord_presence, "")
                });
            }
            row(ui, "Show frame rate", "Display the live FPS counter in the top-left corner.", |ui| {
                ui.checkbox(&mut settings.show_fps, "")
            });
            if CONTROLS_HINT_ENABLED {
                row(
                    ui,
                    "Show keyboard controls panel",
                    "Show the parchment keyboard & mouse controls guide beside the screens when space allows.",
                    |ui| ui.checkbox(&mut settings.show_controls, ""),
                );
            }
        });
}

fn tab_community(ui: &mut Ui, actions: &mut Vec<Action>) {
    let col_w = label_col_width(ui);
    const LEFT_BTN_W: f32 = 164.0;
    const RIGHT_BTN_W: f32 = 154.0;

    plate(ui, "DISCORD & ANNOUNCEMENTS");
    egui::Grid::new("kiu_community_discord")
        .num_columns(2)
        .min_col_width(col_w)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            row(
                ui,
                "Discord server",
                "Join the announcement hub for instant pings whenever new stable releases, Android/ARM64 beta builds, and future multiplayer updates drop.",
                |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let btn = parchment_button(ui, "      Join Discord", vec2(LEFT_BTN_W, 28.0), true);
                        crate::menus::paint_discord_badge(
                            ui.painter(),
                            pos2(btn.rect.left() + 20.0, btn.rect.center().y + 0.5),
                            21.0,
                            1.0,
                        );
                        if btn.clicked() {
                            actions.push(Action::OpenExternalUrl(
                                "https://discord.gg/tuH9AXZ5bU".to_owned(),
                            ));
                        }
                        ui.label(
                            RichText::new("discord.gg/tuH9AXZ5bU")
                                .small()
                                .color(MUTED_INK),
                        );
                    })
                    .response
                },
            );
        });

    ui.add_space(12.0);
    plate(ui, "GITHUB & FEEDBACK");
    egui::Grid::new("kiu_community_github")
        .num_columns(2)
        .min_col_width(col_w)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            row(
                ui,
                "Project repository",
                "Source code, changelogs, build guides, and stable releases on GitHub.",
                |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if parchment_button(ui, "Open GitHub", vec2(LEFT_BTN_W, 28.0), false).clicked() {
                            actions.push(Action::OpenExternalUrl(
                                "https://github.com/Angle-Brackets/UprisingRecompiled".to_owned(),
                            ));
                        }
                        if parchment_button(ui, "Releases", vec2(RIGHT_BTN_W, 28.0), false).clicked() {
                            actions.push(Action::OpenExternalUrl(
                                "https://github.com/Angle-Brackets/UprisingRecompiled/releases"
                                    .to_owned(),
                            ));
                        }
                    })
                    .response
                },
            );
            row(
                ui,
                "Bug reports & beta",
                "File issues with your zakuro.log, or post device/Turnip driver reports in the Android & ARM64 Beta thread.",
                |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if parchment_button(ui, "Report Issue", vec2(LEFT_BTN_W, 28.0), false).clicked()
                        {
                            actions.push(Action::OpenExternalUrl(
                                "https://github.com/Angle-Brackets/UprisingRecompiled/issues"
                                    .to_owned(),
                            ));
                        }
                        if parchment_button(ui, "Android Beta (#37)", vec2(RIGHT_BTN_W, 28.0), false)
                            .clicked()
                        {
                            actions.push(Action::OpenExternalUrl(
                                "https://github.com/Angle-Brackets/UprisingRecompiled/discussions/37"
                                    .to_owned(),
                            ));
                        }
                    })
                    .response
                },
            );
        });

    ui.add_space(12.0);
    plate(ui, "MODS & LAUNCHERS");
    egui::Grid::new("kiu_community_mods")
        .num_columns(2)
        .min_col_width(col_w)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            row(
                ui,
                "GameBanana mods",
                "Browse texture packs, audio replacements, and gameplay mods directly inside Settings -> Mods.",
                |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if parchment_button(ui, "Browse Mod Catalog", vec2(LEFT_BTN_W, 28.0), false)
                            .clicked()
                        {
                            actions.push(Action::OpenModsCatalog);
                        }
                        if parchment_button(ui, "GameBanana Web", vec2(RIGHT_BTN_W, 28.0), false)
                            .clicked()
                        {
                            actions.push(Action::OpenExternalUrl(
                                "https://gamebanana.com/games/6144".to_owned(),
                            ));
                        }
                    })
                    .response
                },
            );
            row(
                ui,
                "Launchers & hubs",
                "Install with Easy Setup on RecompLauncher or discover other native static recompilations on PlayPorted.",
                |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if parchment_button(ui, "RecompLauncher", vec2(LEFT_BTN_W, 28.0), false)
                            .clicked()
                        {
                            actions.push(Action::OpenExternalUrl(
                                "https://recomplauncher.com/game/uprisingrecompiled".to_owned(),
                            ));
                        }
                        if parchment_button(ui, "PlayPorted", vec2(RIGHT_BTN_W, 28.0), false).clicked() {
                            actions.push(Action::OpenExternalUrl(
                                "https://playported.com/ports/2603-kid-icarus-uprising/".to_owned(),
                            ));
                        }
                    })
                    .response
                },
            );
        });
}

fn tab_controls(ui: &mut Ui, menus: &mut Menus, settings: &mut Settings, actions: &mut Vec<Action>) {
    let col_w = label_col_width(ui);
    let cw = combo_width(ui);

    // Quick-reference banner tailored to Touch on Android vs Keyboard & Mouse on Desktop.
    egui::Frame::new()
        .fill(PAPER_LINE)
        .stroke(Stroke::new(1.2, PAPER_SHADOW))
        .corner_radius(6)
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if cfg!(target_os = "android") {
                ui.label(RichText::new("Touch Controls Guide").strong().color(INK));
                ui.add_space(2.0);
                ui.label(
                    RichText::new("Left = Move · Right = Aim & Fire · Pause = In-Game Pause (START) · ☰ = Settings")
                        .small()
                        .color(MUTED_INK),
                );
                ui.label(
                    RichText::new("Tap Powers center (or Air Special Orbs) to use · Tap ‹ / › edges or swipe to scroll Powers")
                        .small()
                        .color(MUTED_INK),
                );
                ui.label(
                    RichText::new("Tap ☰ or system Back = Pause / Settings · Physical gamepads automatically hide the touch overlay in Auto mode")
                        .small()
                        .color(MUTED_INK),
                );
            } else {
                ui.label(RichText::new("Mouse & Fixed Shortcuts").strong().color(INK));
                ui.add_space(2.0);
                ui.label(
                    RichText::new("Mouse Move = Aim / Turn · Scroll = Cycle Powers (all mouse buttons & scroll wheel are rebindable below)")
                        .small()
                        .color(MUTED_INK),
                );
                let layout_hint = if cfg!(any(debug_assertions, feature = "dev-tools")) {
                    "F9 = Cycle Layout · "
                } else {
                    ""
                };
                let move_tip = if settings.sprint_mode.is_dedicated() {
                    format!(
                        "{} = Sprint / Dodge (On Foot) · H = Hide Pause Bottom · 1 / 2 / 3 = Aim Mode · Tab = Fast Forward · {layout_hint}F11 = Fullscreen · Esc = Menu",
                        bind_name(settings.keys.sprint)
                    )
                } else {
                    format!(
                        "Shift = Walk · H = Hide Pause Bottom · 1 / 2 / 3 = Aim Mode · Tab = Fast Forward · {layout_hint}F11 = Fullscreen · Esc = Menu"
                    )
                };
                ui.label(RichText::new(move_tip).small().color(MUTED_INK));
            }
        });

    ui.add_space(8.0);
    binding_mode_selector(ui, menus);
    let flight = menus.bind_flight;
    ui.add_space(6.0);
    let draw_touch_section = |ui: &mut Ui, settings: &mut Settings| {
        plate(ui, "TOUCH OVERLAY");
        egui::Grid::new("kiu_touch_overlay")
            .num_columns(2)
            .min_col_width(col_w)
            .spacing([16.0, 8.0])
            .show(ui, |ui| {
                row(
                    ui,
                    "Battle touch controls",
                    "Virtual multi-touch left stick, Fire+Aim ring, and power pills during KIU battles. Always hides automatically in menus.",
                    |ui| {
                        egui::ComboBox::from_id_salt("kiu_touch_overlay_mode")
                            .width(cw)
                            .selected_text(settings.touch_overlay.label())
                            .show_ui(ui, |ui| {
                                for mode in [TouchOverlayMode::Auto, TouchOverlayMode::AlwaysOn, TouchOverlayMode::Off] {
                                    ui.selectable_value(&mut settings.touch_overlay, mode, mode.label());
                                }
                            })
                            .response
                    },
                );
                row(
                    ui,
                    "Control scale",
                    "Scales virtual stick, Fire ring/pill, and battle action pills (65%-150%) to fit phones and tablets comfortably.",
                    |ui| {
                        ui.add(
                            egui::Slider::new(&mut settings.touch_scale, Settings::TOUCH_SCALE_MIN..=Settings::TOUCH_SCALE_MAX)
                                .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                        )
                    },
                );
                row(
                    ui,
                    "Overlay opacity",
                    "Adjusts translucency of the virtual touch controls (20%-100%).",
                    |ui| {
                        ui.add(
                            egui::Slider::new(&mut settings.touch_opacity, Settings::TOUCH_OPACITY_MIN..=Settings::TOUCH_OPACITY_MAX)
                                .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                        )
                    },
                );
                row(
                    ui,
                    "Left-handed layout",
                    "Mirrors the virtual stick, Fire/Aim zones, and side pills horizontally for left-handed play.",
                    |ui| ui.checkbox(&mut settings.touch_left_handed, ""),
                );
                row(
                    ui,
                    "Separate Fire button",
                    "Replaces the combined Fire+Aim ring with a dedicated Fire button pill and a separate pure-aim drag zone for tablet or claw-grip play.",
                    |ui| ui.checkbox(&mut settings.touch_separate_fire, ""),
                );
                row(
                    ui,
                    "Touch drag fires while aiming",
                    "Dragging across the aim area fires Pit's weapon automatically (applies when Separate Fire button is off); quick-tapping still fires melee/confirm.",
                    |ui| ui.add_enabled(!settings.touch_separate_fire, egui::Checkbox::without_text(&mut settings.touch_fire_while_aiming)),
                );
                row(
                    ui,
                    "Dedicated Sprint / Dodge pill",
                    "Shows a dedicated on-foot Sprint / Dodge pill that integrates with your Sprint mode (Classic, Hold, or Toggle).",
                    |ui| ui.checkbox(&mut settings.touch_show_sprint_pill, ""),
                );
                row(
                    ui,
                    "Free Camera pill",
                    "Shows an optional on-foot Free Camera toggle pill to pan and tilt Pit's camera directly without moving the reticle.",
                    |ui| ui.checkbox(&mut settings.touch_show_free_cam_pill, ""),
                );
            });
    };
    #[cfg(target_os = "android")]
    {
        draw_touch_section(ui, settings);
        ui.add_space(12.0);
    }
    plate(ui, if cfg!(target_os = "android") { "TOUCH AIM & SENSITIVITY" } else { "MOUSE AIM" });
    egui::Grid::new("kiu_mouse_aim")
        .num_columns(2)
        .min_col_width(col_w)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            let aim_by = if cfg!(target_os = "android") { "touch" } else { "mouse" };
            if flight {
                row(ui, "Aim speed", "Reticle sensitivity in air battles.", |ui| {
                    ui.add(egui::Slider::new(&mut settings.air_aim_speed, 0.1..=3.0))
                });
                row(ui, "Invert aim", &format!("Invert horizontal or vertical {aim_by} aim in air battles."), |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        let r1 = ui.checkbox(&mut settings.invert_air_aim_x, "Horizontal");
                        let r2 = ui.checkbox(&mut settings.invert_air_aim_y, "Vertical");
                        r1.union(r2)
                    })
                    .inner
                });
            } else {
                row(ui, "Aim speed", "Camera turn sensitivity in land battles.", |ui| {
                    ui.add(egui::Slider::new(&mut settings.land_aim_speed, 0.1..=5.0))
                });
                row(ui, "Invert aim", &format!("Invert horizontal or vertical {aim_by} aim in land battles."), |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        let r1 = ui.checkbox(&mut settings.invert_land_aim_x, "Horizontal");
                        let r2 = ui.checkbox(&mut settings.invert_land_aim_y, "Vertical");
                        r1.union(r2)
                    })
                    .inner
                });
                row(ui, "Expanded vertical look", "Allow looking +10 deg higher and lower on foot (vs original 3DS stylus box limits).", |ui| {
                    ui.checkbox(&mut settings.expand_land_pitch, "")
                });
                if !cfg!(target_os = "android") {
                    row(
                        ui,
                        "Camera pan mode",
                        "How on-foot mouse look behaves: Direct Camera (default) turns Pit's camera 1:1 at all times like a standard PC shooter; Box Aim moves the reticle inside the center box and lets you hold/toggle Free Camera Pan.",
                        |ui| {
                            egui::ComboBox::from_id_salt("kiu_kb_cam_mode_combo")
                                .width(cw)
                                .selected_text(settings.land_camera_mode.name())
                                .show_ui(ui, |ui| {
                                    for mode in CameraPanMode::ALL {
                                        ui.selectable_value(&mut settings.land_camera_mode, mode, mode.name());
                                    }
                                })
                                .response
                        },
                    );
                    row(
                        ui,
                        "Scroll wheel zooms camera",
                        "Scroll up/down during Land Battles to zoom the camera closer or farther out without holding a modifier (Air Battles still cycle powers; you can also customize Camera Zoom In / Out below).",
                        |ui| ui.checkbox(&mut settings.scroll_wheel_zoom, ""),
                    );
                }
            }
            if !cfg!(target_os = "android") {
                row(
                    ui,
                    "Mouse acceleration",
                    "Off (default): 1:1 raw linear mouse aim in both Air and Land battles. On: softens small, slow mouse movements for finer micro-adjustments.",
                    |ui| ui.checkbox(&mut settings.mouse_acceleration, ""),
                );
                row(
                    ui,
                    "Menu mouse hover",
                    "Highlight in-game pause menus and confirmation dialogs when hovering with the mouse cursor (never auto-clicks frontend buttons).",
                    |ui| ui.checkbox(&mut settings.menu_mouse_hover, ""),
                );
            }
        });

    ui.add_space(12.0);
    plate(ui, if flight { "BARREL ROLL" } else { "SPRINT & DODGE" });
    egui::Grid::new("kiu_kb_sprint_mode")
        .num_columns(2)
        .min_col_width(col_w)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            if flight {
                row(
                    ui,
                    "Manual barrel roll",
                    "Disable accidental stick-flick barrel rolls in Air Battles and press Barrel Roll to roll in the direction you are holding.",
                    |ui| ui.checkbox(&mut settings.air_manual_barrel_roll, ""),
                );
            } else {
                row(
                    ui,
                    "Sprint / Dodge mode",
                    if cfg!(target_os = "android") {
                        "Controls how on-foot sprinting and the Touch Sprint pill behave (independent of Controller). Classic uses stick flick. Hold sprints while holding the Sprint pill; Toggle switches default movement between Walking and Sprinting."
                    } else {
                        "Keyboard & Mouse sprint mode (independent of Controller). Classic uses WASD snap. Dedicated Button (Hold) sprints while holding the Sprint key; Dedicated Button (Toggle) toggles default movement between Walking and Sprinting."
                    },
                    |ui| {
                        egui::ComboBox::from_id_salt("kiu_kb_sprint_mode_combo")
                            .width(cw)
                            .selected_text(settings.sprint_mode.name())
                            .show_ui(ui, |ui| {
                                for mode in SprintMode::ALL {
                                    ui.selectable_value(&mut settings.sprint_mode, mode, mode.name());
                                }
                            })
                            .response
                    },
                );
                row(
                    ui,
                    "Lock-on only reposition dash",
                    "Only trigger Pit's close-range blue reposition dash while actively locked onto a target (prevents accidental reposition dashes when sweeping the reticle over nearby enemies).",
                    |ui| ui.checkbox(&mut settings.reposition_dash_lock_on_only, ""),
                );
                if !cfg!(target_os = "android") {
                    row(
                        ui,
                        "Walk by default",
                        "Move at walking pace with WASD on foot by default. Hold Shift (Classic) or use Sprint (Dedicated) to move at full speed.",
                        |ui| ui.checkbox(&mut settings.walk_by_default, ""),
                    );
                }
            }
        });

    if cfg!(target_os = "android") {
        // On Android, keep the Touch Controls tab focused and clutter-free; external
        // USB/Bluetooth keyboard bindings remain available inside a collapsed drawer.
        ui.add_space(10.0);
        egui::CollapsingHeader::new(RichText::new("External Keyboard Bindings (USB / Bluetooth)").strong().color(INK))
            .id_salt("kiu_android_ext_kb_header")
            .default_open(false)
            .show(ui, |ui| {
                ui.add_space(4.0);
                draw_keyboard_rebind_sections(ui, menus, settings, col_w);
            });
        draw_preset_transfer_section(ui, menus, actions, PresetExportScope::Controls, "kiu_controls_presets_android");
        return;
    }

    draw_keyboard_rebind_sections(ui, menus, settings, col_w);

    #[cfg(not(target_os = "android"))]
    {
        ui.add_space(12.0);
        draw_touch_section(ui, settings);
    }

    draw_preset_transfer_section(ui, menus, actions, PresetExportScope::Controls, "kiu_controls_presets");
}

/// Ground / Flight selector for the bindings tabs; switching drops any rebind in progress.
fn binding_mode_selector(ui: &mut Ui, menus: &mut Menus) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        for (flight, name) in [(false, "Ground"), (true, "Flight")] {
            if parchment_button(ui, name, vec2(138.0, 30.0), menus.bind_flight == flight).clicked()
                && menus.bind_flight != flight
            {
                menus.bind_flight = flight;
                menus.rebinding = None;
                menus.rebinding_pad = None;
                menus.rebind_capture.clear();
            }
        }
    });
    ui.add_space(4.0);
}

/// Explanatory parchment hover/X-tip descriptions and active state for custom rebindable
/// actions in **Settings → Keyboard & Mouse** and **Settings → Controller**.
/// Returns `(inactive, hint)`: when `inactive` is true (e.g. `Barrel Roll` while `Manual barrel roll`
/// is off, or `Sprint / Dodge` while `Sprint / Dodge mode` is `Classic`), the row is dimmed and
/// hovering/pressing X explicitly warns the player to enable the parent toggle above.
fn binding_action_state(
    action_name: &str,
    manual_barrel_roll: bool,
    dedicated_sprint: bool,
    is_keyboard: bool,
) -> (bool, &'static str) {
    match action_name {
        "Barrel Roll" => {
            if !manual_barrel_roll {
                let warn = if is_keyboard {
                    "Inactive — enable \"Manual barrel roll\" above to use this binding! While off, Air Battles use classic opposite-direction snap rolls and Left Shift acts as slow-walk."
                } else {
                    "Inactive — enable \"Manual barrel roll\" above to use this binding! While off, Air Battles use classic Left Stick flick rolls and this button does not trigger a roll."
                };
                (true, warn)
            } else {
                (
                    false,
                    "Triggers a barrel roll in your held flight direction (or your last direction if neutral) in Air Battles, even while firing. Stick-flick barrel rolls are disabled.",
                )
            }
        }
        "Sprint / Dodge" => {
            if !dedicated_sprint {
                let warn = if is_keyboard {
                    "Inactive — set \"Sprint / Dodge mode\" above to Dedicated Button (Hold or Toggle) to use this binding! In Classic mode, double-tap WASD to dash and hold Shift to walk."
                } else {
                    "Inactive — set \"Sprint / Dodge mode\" above to Dedicated Button (Hold or Toggle) to use this binding! In Classic mode, flick the Left Stick to dash."
                };
                (true, warn)
            } else {
                (
                    false,
                    "Hold to sprint on foot (Hold mode), or press to toggle default movement between Walking and Sprinting (Toggle mode).",
                )
            }
        }
        "Tap Dodge (Land)" => (
            false,
            "Triggers an instant dash/dodge burst on Land in your held movement direction (or a quick backstep when standing still) without flicking the stick — works even while sprinting.",
        ),
        "Z-Target / Level Camera (R)" | "Z-Target / Recenter (R)" => (
            false,
            "Tap on foot to snap the camera and reticle onto a nearby enemy, or hold to stay locked on while circle-strafing. Outside combat, levels the camera.",
        ),
        "Free Camera Pan (Hold)" | "Free Camera Pan" => (
            false,
            "Hold on foot to pan the camera freely without moving Pit's aiming reticle.",
        ),
        "Center Camera" => (
            false,
            "Instantly centers both the camera and reticle directly behind Pit without locking onto an enemy.",
        ),
        "Camera Zoom In (Land)" => (false, "Zooms the on-foot camera closer to Pit in 5% steps."),
        "Camera Zoom Out (Land)" => (false, "Zooms the on-foot camera further behind Pit in 5% steps."),
        "Cycle Camera Zoom (Land)" => (
            false,
            "Cycles the on-foot camera distance through Default (100%), Far (135%), and Very Far (170%) on a single button.",
        ),
        "Center Reticle (Y)" | "Recenter Reticle (Y)" => (
            false,
            "Centers only the aiming reticle (and pauses gyro aim while held so you can recenter your wrists).",
        ),
        "Exit Vehicle" => (
            false,
            "Dismounts from the Exo Tank, Cherubot, or Aether Ring directly without tapping the bottom touch screen.",
        ),
        "Vehicle Special (Dash / Jump / Shield)" => (
            false,
            "Triggers the Exo Tank dash, Cherubot jump/hover, or Aether Ring shield directly without tapping the touch screen.",
        ),
        "Toggle Bottom Screen" => (false, "Shows or hides the classic 3DS bottom screen overlay at any time."),
        "Toggle Match Team Bars" => (
            false,
            "Smoothly slides the Light vs. Dark team healthbars off-screen or back on during Together mode matches.",
        ),
        _ => (false, ""),
    }
}

fn draw_keyboard_rebind_sections(ui: &mut Ui, menus: &mut Menus, settings: &mut Settings, col_w: f32) {
    let was_rebinding = menus.rebinding;
    let flight = menus.bind_flight;
    let mut rebind_btn_clicked = false;
    let mut pending_lmb_rebind: Option<(usize, bool)> = None;
    let mut pending_unbind: Option<(usize, bool)> = None;
    {
        let ground_binds = settings.keys.all();
        let flight_binds = settings.flight_keys.all();
        let manual_barrel_roll = settings.air_manual_barrel_roll;
        let dedicated_sprint = settings.sprint_mode.is_dedicated();
        let mut draw_action_grid = |ui: &mut Ui, menus: &mut Menus, id: &str, actions: &[(usize, &str)], target_flight: bool| {
            let binds = if target_flight { &flight_binds } else { &ground_binds };
            egui::Grid::new(id)
                .num_columns(2)
                .min_col_width(col_w)
                .spacing([16.0, 6.0])
                .show(ui, |ui| {
                    for &(idx, action_name) in actions {
                        let (inactive, action_hint) =
                            binding_action_state(action_name, manual_barrel_roll, dedicated_sprint, true);
                        let label_rect = if inactive {
                            ui.label(RichText::new(action_name).color(MUTED_INK)).rect
                        } else {
                            ui.label(action_name).rect
                        };
                        let active = menus.rebinding == Some(idx) && menus.rebind_flight == target_flight;
                        let bound = binds[idx];
                        let text = if active {
                            menus
                                .rebind_capture
                                .preview_label()
                                .unwrap_or_else(|| "Press key / combo...".to_owned())
                        } else {
                            bind_name(bound)
                        };
                        let row_resp = ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if inactive && !active {
                                ui.multiply_opacity(0.55);
                            }
                            let btn = parchment_button(ui, &text, vec2(188.0, 26.0), active);
                            if btn.clicked() {
                                rebind_btn_clicked = true;
                                if active {
                                    pending_lmb_rebind = Some((idx, target_flight));
                                    menus.rebinding = None;
                                } else {
                                    menus.rebinding = Some(idx);
                                    menus.rebind_flight = target_flight;
                                    menus.rebind_capture.clear();
                                    menus.rebinding_pad = None;
                                }
                            }
                            if Keys::is_optional(idx) && bound != KeyBind::Unbound {
                                if parchment_button(ui, "×", vec2(28.0, 26.0), false)
                                    .on_hover_text("Clear optional binding (leave unbound)")
                                    .clicked()
                                {
                                    rebind_btn_clicked = true;
                                    pending_unbind = Some((idx, target_flight));
                                    if active {
                                        menus.rebinding = None;
                                        menus.rebind_capture.clear();
                                    }
                                }
                            }
                            btn
                        });
                        let hint = if active { "" } else { action_hint };
                        row_tip(ui, action_name, hint, label_rect.union(row_resp.response.rect), &row_resp.inner);
                        ui.end_row();
                    }
                });
        };

        ui.add_space(12.0);
        plate(ui, "MOVEMENT & COMBAT");
        if flight {
            draw_action_grid(ui, menus, "kiu_kb_flight", &Keys::KIU_FLIGHT_ACTIONS, true);
        } else {
            draw_action_grid(ui, menus, "kiu_kb_combat", &Keys::KIU_COMBAT_ACTIONS, false);
            ui.add_space(6.0);
            ui.label(RichText::new("Vehicles (Exo Tank, Cherubot, Aether Ring)").small().color(MUTED_INK));
            draw_action_grid(ui, menus, "kiu_kb_vehicle", &Keys::KIU_VEHICLE_ACTIONS, false);
        }

        ui.add_space(12.0);
        plate(ui, "MENUS & SCREENS (BOTH MODES)");
        draw_action_grid(ui, menus, "kiu_kb_menus", &Keys::KIU_MENU_ACTIONS, false);

        ui.add_space(10.0);
        let extra_hdr = egui::CollapsingHeader::new(RichText::new("Extra 3DS Buttons (ZR / C-Stick)").strong().color(INK))
            .id_salt("kiu_kb_extra_header")
            .default_open(false)
            .show(ui, |ui| {
                ui.add_space(4.0);
                draw_action_grid(ui, menus, "kiu_kb_extra", &Keys::KIU_EXTRA_ACTIONS, false);
            });
        crate::pad_nav::record_settings_row(ui.ctx(), extra_hdr.header_response.id);
    }
    if let Some((idx, target_flight)) = pending_lmb_rebind {
        let bind = menus.rebind_capture.commit_with(InputAtom::Mouse(MouseBind::Left));
        settings.keys_for_mut(target_flight).rebind(idx, bind);
    }
    if let Some((idx, target_flight)) = pending_unbind {
        settings.keys_for_mut(target_flight).rebind(idx, KeyBind::Unbound);
    }

    ui.add_space(10.0);
    let mut reset_clicked = false;
    let (reset_label, reset_tip) = if flight {
        ("Reset Flight Keys", "Puts the Flight bindings back to the defaults. Ground bindings stay as they are.")
    } else {
        ("Reset Ground Keys", "Puts the Ground, vehicle, and menu bindings back to the defaults. Flight bindings stay as they are.")
    };
    if parchment_button(ui, reset_label, vec2(160.0, 28.0), false).on_hover_text(reset_tip).clicked() {
        reset_clicked = true;
        *settings.keys_for_mut(flight) = Keys::default();
        menus.rebinding = None;
        menus.rebind_capture.clear();
    }
    // Also bind Left Click (or e.g. Ctrl + Left Click) if the user left-clicks outside the settings panel
    // while listening, without interfering with sliders, checkboxes, tabs, Reset, or Back inside the panel.
    if let Some(idx) = was_rebinding {
        if menus.rebinding == Some(idx)
            && !rebind_btn_clicked
            && !reset_clicked
            && ui.input(|i| i.pointer.primary_clicked())
            && !ui.ctx().is_pointer_over_egui()
        {
            let bind = menus.rebind_capture.commit_with(InputAtom::Mouse(MouseBind::Left));
            settings.keys_for_mut(menus.rebind_flight).rebind(idx, bind);
            menus.rebinding = None;
        }
    }
    ui.add_space(4.0);
    ui.label(
        RichText::new("Press Esc to cancel. Press any key, mouse button (LMB, RMB, Middle, Mouse 4/5+), scroll wheel, or hold multiple keys together (e.g. Ctrl + Scroll Up, Shift + E, Q + E) to bind a combo. Multiple actions can share the same binding.")
            .small()
            .color(MUTED_INK),
    );
    ui.add_space(2.0);
    ui.label(
        RichText::new("Tip: Firing requires Kid Icarus: Uprising's in-game Options → Controls to stay on the default layout (imported saves may change it).")
            .small()
            .color(MUTED_INK),
    );
}

fn stick_scope(ui: &mut Ui, tag: &str, stick: (f32, f32), deadzone: f32) {
    let size = 48.0_f32;
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    let center = pos2(rect.center().x + 2.0, rect.center().y + 2.0);
    let radius = size * 0.5 - 4.5;

    // Outer parchment dial + crosshair.
    painter.circle_filled(center, radius, PAPER);
    painter.circle_stroke(center, radius, Stroke::new(1.3, INK));
    painter.line_segment([pos2(center.x - radius + 3.0, center.y), pos2(center.x + radius - 3.0, center.y)], Stroke::new(0.8, PAPER_SHADOW));
    painter.line_segment([pos2(center.x, center.y - radius + 3.0), pos2(center.x, center.y + radius - 3.0)], Stroke::new(0.8, PAPER_SHADOW));

    // Live deadzone ring.
    let dz_r = (deadzone.clamp(0.03, 0.45) * radius).max(2.0);
    painter.circle_filled(center, dz_r, Color32::from_rgba_unmultiplied(222, 32, 36, 26));
    painter.circle_stroke(center, dz_r, Stroke::new(1.0, Color32::from_rgba_unmultiplied(222, 32, 36, 140)));

    // Clean corner tag (`L` / `R`) positioned clear of the dial border.
    let label = painter.layout_no_wrap(tag.to_owned(), FontId::proportional(9.5), MUTED_INK);
    painter.galley(pos2(rect.min.x, rect.min.y - 1.0), label, MUTED_INK);

    // Live stick dot (up is +Y from gilrs -> -Y on screen).
    let mag = stick.0.hypot(stick.1);
    let (sx, sy) = if mag > 1.0 { (stick.0 / mag, stick.1 / mag) } else { stick };
    let dot_pos = center + vec2(sx * (radius - 3.5), -sy * (radius - 3.5));
    let active = mag > deadzone;
    painter.circle_filled(dot_pos, 3.6, if active { RED } else { INK });
    painter.circle_stroke(dot_pos, 3.6, Stroke::new(1.0, Color32::WHITE));
}

fn tab_controller(
    ui: &mut Ui,
    menus: &mut Menus,
    settings: &mut Settings,
    pad_snapshot: Option<&GamepadSnapshot>,
    actions: &mut Vec<Action>,
) {
    let default_snap = GamepadSnapshot::default();
    let snap = pad_snapshot.unwrap_or(&default_snap);
    let effective_style = match settings.pad_labels {
        ButtonLabels::Auto => snap.detected_style,
        other => other,
    };

    if !snap.connected.is_empty() || snap.gyro_device.is_some() {
        // Keep the live stick scopes responsive while a controller is attached.
        ui.ctx().request_repaint();
    }

    // Connected controller banner + live L/R stick & deadzone preview.
    egui::Frame::new()
        .fill(PAPER_LINE)
        .stroke(Stroke::new(1.2, PAPER_SHADOW))
        .corner_radius(6)
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        let (dot_rect, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
                        let any_connected = !snap.connected.is_empty() || snap.gyro_device.is_some();
                        let dot_color = if !any_connected {
                            Color32::from_rgb(154, 142, 130)
                        } else {
                            Color32::from_rgb(44, 142, 74)
                        };
                        ui.painter().circle_filled(dot_rect.center(), 4.2, dot_color);
                        ui.painter().circle_stroke(dot_rect.center(), 4.2, Stroke::new(1.0, INK));
                        let heading = match snap.connected.as_slice() {
                            [] => snap
                                .gyro_device
                                .as_ref()
                                .map(|g| format!("{g} (HID)"))
                                .unwrap_or_else(|| "No controller detected".to_owned()),
                            [one] => one.clone(),
                            [first, rest @ ..] => format!("{first} (+{} more)", rest.len()),
                        };
                        ui.label(RichText::new(heading).strong().color(INK));
                    });
                    ui.add_space(2.0);
                    let status_sub = match &snap.gyro_device {
                        Some(g) => format!("Gyro active ({g}) · Hold R / Y / Center Camera to pause gyro while ratcheting."),
                        None => "Both triggers (LT/RT) and LB fire in battle. Supports DualSense, DS4, Switch Pro & Steam Deck gyro.".to_owned(),
                    };
                    ui.label(RichText::new(status_sub).small().color(MUTED_INK));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    stick_scope(ui, "R", snap.right_stick, settings.pad_deadzone);
                    ui.add_space(6.0);
                    stick_scope(ui, "L", snap.left_stick, settings.pad_deadzone);
                });
            });
        });

    ui.add_space(10.0);
    plate(ui, "LAYOUT PRESET");
    let presets = [
        ("Default (All Fire)", PadButtons::default()),
        ("Swap RB / RT", PadButtons::swap_r_zr()),
        ("No ZL / ZR", PadButtons::no_secondary_triggers()),
    ];
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        for (name, preset) in presets {
            let active = settings.pad == preset;
            if parchment_button(ui, name, vec2(138.0, 28.0), active)
                .on_hover_text("Sets the Ground and Flight buttons to this layout.")
                .clicked()
            {
                settings.flight_pad = preset.clone();
                settings.pad = preset;
                menus.rebinding_pad = None;
            }
        }
    });
    ui.add_space(8.0);
    let col_w = label_col_width(ui);
    let cw = combo_width(ui);
    egui::Grid::new("kiu_pad_labels")
        .num_columns(2)
        .min_col_width(col_w)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            if !cfg!(target_os = "android") {
                row(
                    ui,
                    "Use SDL3 controller backend",
                    "Uses SDL3's unified Gamepad + HIDAPI backend for Xbox, PlayStation, Switch / Switch 2 (USB), 8BitDo, Steam Deck, and third-party controllers with built-in gyro. Uncheck to fall back to the legacy controller backend.",
                    |ui| {
                        ui.checkbox(
                            &mut settings.use_sdl_controller,
                            "Enabled (Recommended)",
                        )
                    },
                );
            }
            let auto_suffix = if settings.pad_labels == ButtonLabels::Auto {
                match snap.detected_style {
                    ButtonLabels::Xbox => "Auto (Xbox / Deck)",
                    ButtonLabels::PlayStation => "Auto (PlayStation)",
                    ButtonLabels::Nintendo => "Auto (Nintendo)",
                    _ => "Auto (Generic)",
                }
            } else {
                settings.pad_labels.name()
            };
            row(ui, "Button labels", "Choose button names matching your controller (does not change bindings).", |ui| {
                egui::ComboBox::from_id_salt("kiu_pad_label_style")
                    .width(cw)
                    .selected_text(auto_suffix)
                    .show_ui(ui, |ui| {
                        for style in ButtonLabels::ALL {
                            ui.selectable_value(&mut settings.pad_labels, style, style.name());
                        }
                    })
                    .response
            });
            row(
                ui,
                "Button prompts",
                "Dynamically replace in-game 3DS shared-font button icons to match your active Keyboard & Mouse or Controller bindings live.",
                |ui| {
                    egui::ComboBox::from_id_salt("kiu_pad_button_prompts")
                        .width(cw)
                        .selected_text(settings.button_prompts.name())
                        .show_ui(ui, |ui| {
                            for style in ButtonPromptStyle::ALL {
                                ui.selectable_value(&mut settings.button_prompts, style, style.name());
                            }
                        })
                        .response
                },
            );
        });

    ui.add_space(12.0);
    binding_mode_selector(ui, menus);
    let flight = menus.bind_flight;
    ui.add_space(6.0);
    plate(ui, "STICK & GYRO AIM");
    egui::Grid::new("kiu_pad_aim")
        .num_columns(2)
        .min_col_width(col_w)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            let (speed, invert_x, invert_y, battles) = if flight {
                (&mut settings.pad_air_speed, &mut settings.pad_invert_air_x, &mut settings.pad_invert_air_y, "air")
            } else {
                (&mut settings.pad_land_speed, &mut settings.pad_invert_land_x, &mut settings.pad_invert_land_y, "land")
            };
            let speed_tip = if flight {
                "Right-stick reticle speed multiplier in air battles."
            } else {
                "Right-stick camera turn speed multiplier in land battles."
            };
            row(ui, "Aim speed", speed_tip, |ui| {
                ui.add(egui::Slider::new(speed, 0.3..=2.5).custom_formatter(|v, _| format!("{v:.2}x")))
            });
            row(ui, "Invert aim", &format!("Invert horizontal or vertical stick & gyro aiming in {battles} battles."), |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let r1 = ui.checkbox(invert_x, "Horizontal");
                    let r2 = ui.checkbox(invert_y, "Vertical");
                    r1.union(r2)
                })
                .inner
            });
            if !flight {
                row(
                    ui,
                    "Right stick camera",
                    "How the Right Stick controls camera & reticle on foot, independent of Gyro. Set it to Direct Camera and Gyro to Box Aim to turn the camera with the stick while the gyro aims the reticle, like mouse aim.",
                    |ui| {
                        egui::ComboBox::from_id_salt("kiu_pad_stick_cam_mode_combo")
                            .width(cw)
                            .selected_text(settings.pad_stick_camera_mode.name())
                            .show_ui(ui, |ui| {
                                for mode in CameraPanMode::ALL {
                                    ui.selectable_value(&mut settings.pad_stick_camera_mode, mode, mode.name());
                                }
                            })
                            .response
                    },
                );
                row(
                    ui,
                    "Gyro camera",
                    "How Gyro controls camera & reticle on foot, independent of the Right Stick.",
                    |ui| {
                        ui.add_enabled_ui(settings.pad_gyro, |ui| {
                            egui::ComboBox::from_id_salt("kiu_pad_gyro_cam_mode_combo")
                                .width(cw)
                                .selected_text(settings.pad_gyro_camera_mode.name())
                                .show_ui(ui, |ui| {
                                    for mode in CameraPanMode::ALL {
                                        ui.selectable_value(&mut settings.pad_gyro_camera_mode, mode, mode.name());
                                    }
                                })
                                .response
                        })
                        .inner
                    },
                );
                row(ui, "Expanded vertical look", "Allow looking +10 deg higher and lower on foot (vs original 3DS stylus box limits).", |ui| {
                    ui.checkbox(&mut settings.expand_land_pitch, "")
                });
            }
            row(ui, "Stick deadzone", "Inner stick radius ignored to prevent drift (shown by red ring above). Both modes.", |ui| {
                ui.add(
                    egui::Slider::new(&mut settings.pad_deadzone, 0.03..=0.30)
                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
                )
            });
            row(ui, "Gyro aiming", "Enable motion / IR aiming on DualSense, DualShock 4, Switch Pro, Joy-Con, Wii Remote, Steam Deck, or DS4Windows / Cemuhook DSU UDP. Both modes.", |ui| {
                ui.checkbox(&mut settings.pad_gyro, "")
            });
            row(
                ui,
                "Gyro space",
                "Local uses controller-local yaw with a slight roll blend. Global (World) aligns horizontal turning to real-world gravity so aiming feels consistent whether you hold the controller flat, tilted back, or upright (requires accelerometer; falls back to Local if unavailable).",
                |ui| {
                    ui.add_enabled_ui(settings.pad_gyro, |ui| {
                        let cw = 186.0f32.min(ui.available_width());
                        egui::ComboBox::from_id_salt("kiu_pad_gyro_space_combo")
                            .width(cw)
                            .selected_text(settings.pad_gyro_space.name())
                            .show_ui(ui, |ui| {
                                for space in GyroSpace::ALL {
                                    ui.selectable_value(&mut settings.pad_gyro_space, space, space.name());
                                }
                            })
                            .response
                    })
                    .inner
                },
            );
            #[cfg(not(target_os = "android"))]
            row(
                ui,
                "DS4Windows / DSU UDP",
                "Receive gyro from DS4Windows, BetterJoy, DualSenseX, or SteamDeckGyroDSU over Cemuhook UDP (default 127.0.0.1:26760) when no direct HID gyro controller is open.",
                |ui| {
                    ui.add_enabled_ui(settings.pad_gyro, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.checkbox(&mut settings.dsu_gyro, "");
                            ui.add_enabled_ui(settings.dsu_gyro, |ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut settings.dsu_host)
                                        .desired_width(96.0)
                                        .hint_text("127.0.0.1"),
                                );
                                ui.label(":");
                                ui.add(
                                    egui::DragValue::new(&mut settings.dsu_port)
                                        .range(1..=65535)
                                        .speed(1),
                                );
                                ui.checkbox(&mut settings.dsu_prefer, "Prefer DSU")
                                    .on_hover_text("Use DSU UDP gyro even when a native HID or SDL controller gyro is also present (e.g. DS4Windows custom curve).");
                            });
                        });
                        if let Some(active_gyro) = &snap.gyro_device {
                            ui.label(RichText::new(format!("Active gyro: {active_gyro}")).small().color(MUTED_INK));
                        }
                    })
                    .response
                },
            );
            row(ui, "Gyro sensitivity", "Motion-aim sensitivity multiplier. Both modes.", |ui| {
                ui.add_enabled(
                    settings.pad_gyro,
                    egui::Slider::new(&mut settings.pad_gyro_speed, 0.2..=3.0)
                        .custom_formatter(|v, _| format!("{v:.2}x")),
                )
            });
            row(
                ui,
                "Gyro pointer in menus",
                "Point at the game's menus with the gyro like a mouse: buttons highlight as you point at them and ZR presses them (hold to drag). Your Recenter Reticle button recenters the pointer, and in menus it does nothing else. The D-pad and stick still navigate; the pointer hides until you point again.",
                |ui| ui.add_enabled(settings.pad_gyro, egui::Checkbox::without_text(&mut settings.pad_gyro_menu_pointer)),
            );
            row(ui, "Zero-drift calibration", "Recalibrate resting gyro offset if you notice any slow drift.", |ui| {
                let resp = parchment_button(ui, "Calibrate Gyro", vec2(138.0, 26.0), false);
                if resp.clicked() {
                    actions.push(Action::CalibrateGyro);
                }
                resp
            });
        });

    ui.add_space(12.0);
    plate(ui, if flight { "BARREL ROLL" } else { "SPRINT & DODGE" });
    egui::Grid::new("kiu_pad_sprint_mode")
        .num_columns(2)
        .min_col_width(col_w)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            if flight {
                row(
                    ui,
                    "Manual barrel roll",
                    "Disable accidental stick-flick barrel rolls in Air Battles and press Barrel Roll to roll in the direction you are holding.",
                    |ui| ui.checkbox(&mut settings.air_manual_barrel_roll, ""),
                );
            } else {
                row(
                    ui,
                    "Sprint / Dodge mode",
                    "Controller sprint mode (independent of Keyboard & Mouse). Classic dashes on Left Stick flick. Dedicated Button (Hold) sprints while holding the Sprint button; Dedicated Button (Toggle) toggles default movement between Walking and Sprinting.",
                    |ui| {
                        egui::ComboBox::from_id_salt("kiu_pad_sprint_mode_combo")
                            .width(cw)
                            .selected_text(settings.pad_sprint_mode.name())
                            .show_ui(ui, |ui| {
                                for mode in SprintMode::ALL {
                                    ui.selectable_value(&mut settings.pad_sprint_mode, mode, mode.name());
                                }
                            })
                            .response
                    },
                );
                row(
                    ui,
                    "Lock-on only reposition dash",
                    "Only trigger Pit's close-range blue reposition dash while actively locked onto a target (prevents accidental reposition dashes when sweeping the reticle over nearby enemies).",
                    |ui| ui.checkbox(&mut settings.reposition_dash_lock_on_only, ""),
                );
            }
        });

    ui.add_space(12.0);
    plate(ui, "ACTION BINDINGS");
    let manual_barrel_roll = settings.air_manual_barrel_roll;
    let pad_dedicated_sprint = settings.pad_sprint_mode.is_dedicated();
    let draw_pad_grid = |ui: &mut Ui, menus: &mut Menus, id: &str, actions: &[(usize, &str, bool)], pad: &mut PadButtons, target_flight: bool| {
        let mut all = pad.all_mut();
        egui::Grid::new(id)
            .num_columns(2)
            .min_col_width(col_w)
            .spacing([16.0, 6.0])
            .show(ui, |ui| {
                for &(idx, action_name, optional) in actions {
                    let (inactive, action_hint) =
                        binding_action_state(action_name, manual_barrel_roll, pad_dedicated_sprint, false);
                    let label_rect = if inactive {
                        ui.label(RichText::new(action_name).color(MUTED_INK)).rect
                    } else {
                        ui.label(action_name).rect
                    };
                    let active = menus.rebinding_pad == Some(idx) && menus.rebind_flight == target_flight;
                    let bound = *all[idx].1;
                    let text = if active {
                        "Press button..."
                    } else {
                        button_label(bound, effective_style)
                    };
                    let row_resp = ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if inactive && !active {
                            ui.multiply_opacity(0.55);
                        }
                        let btn = parchment_button(ui, text, vec2(138.0, 26.0), active);
                        if btn.clicked() {
                            menus.rebinding_pad = Some(idx);
                            menus.rebind_flight = target_flight;
                            menus.rebinding = None;
                            menus.rebind_capture.clear();
                        }
                        if optional && bound != gilrs::Button::Unknown {
                            if parchment_button(ui, "×", vec2(28.0, 26.0), false)
                                .on_hover_text("Clear optional binding (leave unbound)")
                                .clicked()
                            {
                                *all[idx].1 = gilrs::Button::Unknown;
                                if active {
                                    menus.rebinding_pad = None;
                                }
                            }
                        }
                        btn
                    });
                    let hint = if active { "" } else { action_hint };
                    row_tip(ui, action_name, hint, label_rect.union(row_resp.response.rect), &row_resp.inner);
                    ui.end_row();
                }
            });
    };
    if flight {
        draw_pad_grid(ui, menus, "kiu_pad_flight", &PadButtons::KIU_FLIGHT_ACTIONS, &mut settings.flight_pad, true);
    } else {
        draw_pad_grid(ui, menus, "kiu_pad_actions", &PadButtons::KIU_GROUND_ACTIONS, &mut settings.pad, false);
        ui.add_space(6.0);
        ui.label(RichText::new("Vehicles (Exo Tank, Cherubot, Aether Ring)").small().color(MUTED_INK));
        draw_pad_grid(ui, menus, "kiu_pad_vehicle", &PadButtons::KIU_VEHICLE_ACTIONS, &mut settings.pad, false);
    }
    ui.add_space(12.0);
    plate(ui, "MENUS & SCREENS (BOTH MODES)");
    draw_pad_grid(ui, menus, "kiu_pad_shared", &PadButtons::KIU_SHARED_ACTIONS, &mut settings.pad, false);
    ui.add_space(8.0);
    let (reset_label, reset_tip) = if flight {
        ("Reset Flight Buttons", "Puts the Flight buttons back to the default layout. Ground buttons stay as they are.")
    } else {
        ("Reset Ground Buttons", "Puts the Ground, vehicle, and menu buttons back to the default layout. Flight buttons stay as they are.")
    };
    if parchment_button(ui, reset_label, vec2(170.0, 28.0), false).on_hover_text(reset_tip).clicked() {
        *settings.pad_for_mut(flight) = PadButtons::default();
        menus.rebinding_pad = None;
    }

    ui.add_space(8.0);
    let pad_hint = "Press Esc to cancel rebinding, or Backspace to unbind. Multiple actions can share the same button (e.g. Confirm + Sprint / Dodge). Fixed sticks: Left = Move, Right = Aim, R3 (Click) = Bottom screen, Home = Pause.";
    ui.label(RichText::new(pad_hint).small().color(MUTED_INK));
    if let Some(other) = settings.pad.center_camera_taken_by(settings.pad_sprint_mode.is_dedicated()).filter(|_| !flight) {
        ui.add_space(2.0);
        ui.label(
            RichText::new(format!(
                "Center Camera shares {} with {other}, which takes it on foot. Move one of them to use both.",
                button_label(settings.pad.center_camera, effective_style)
            ))
            .small()
            .color(MUTED_INK),
        );
    }
    ui.add_space(2.0);
    ui.label(
        RichText::new("Tip: Firing requires Kid Icarus: Uprising's in-game Options → Controls to stay on the default layout (imported saves may change it).")
            .small()
            .color(MUTED_INK),
    );

    draw_preset_transfer_section(ui, menus, actions, PresetExportScope::Controls, "kiu_controller_presets");
}

fn format_mod_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

fn mod_badge(ui: &mut Ui, label: &str, fill: Color32, text_color: Color32) {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(6, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(label).small().strong().color(text_color));
        });
}

fn tab_mods(ui: &mut Ui, menus: &mut Menus, settings: &mut Settings, actions: &mut Vec<Action>) {
    use crate::mod_manager::ModWorkerState;

    let busy = menus.mods.worker.is_busy();
    if busy || menus.mods.worker.catalog_loading {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    }

    // --- Section 1: Import Mods & Texture Packs ---
    plate(ui, "IMPORT MODS & TEXTURE PACKS");

    ui.horizontal_wrapped(|ui| {
        ui.add_enabled_ui(!busy && !menus.dialog_open, |ui| {
            if parchment_button(ui, "Import Archive...", vec2(142.0, 28.0), true)
                .on_hover_text("Import a .zip, .7z, .tar.gz, .rar, .ips, or .bps mod or texture pack.")
                .clicked()
            {
                actions.push(Action::ImportModArchive);
            }
            if parchment_button(ui, "Import Folder...", vec2(126.0, 28.0), false)
                .on_hover_text("Import an extracted texture pack or RomFS/ExeFS mod folder.")
                .clicked()
            {
                actions.push(Action::ImportModFolder);
            }
        });
        if parchment_button(ui, "Open Mods Folder", vec2(138.0, 28.0), false)
            .on_hover_text("Open the game's mods folder in your system file manager.")
            .clicked()
        {
            actions.push(Action::OpenModsFolder);
        }
    });

    ui.add_space(4.0);
    ui.label(
        RichText::new("Tip: Drag & drop a .zip archive or mod folder straight onto the window to import it.")
            .small()
            .color(MUTED_INK),
    );

    ui.add_space(8.0);
    // Quick URL importer (GameBanana / GitHub Releases / direct archive URL).
    let avail_w = ui.available_width();
    let btn_w = 122.0_f32;
    let edit_w = (avail_w - btn_w - 10.0).max(140.0);
    let mut trigger_fetch = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.add_enabled_ui(!busy, |ui| {
            let resp = ui.add(
                egui::TextEdit::singleline(&mut menus.mods.worker.url_input)
                    .desired_width(edit_w)
                    .min_size(vec2(edit_w, 26.0))
                    .vertical_align(egui::Align::Center)
                    .hint_text("GameBanana URL (e.g. gamebanana.com/mods/734332), GitHub, or .zip link..."),
            );
            let url_nonempty = !menus.mods.worker.url_input.trim().is_empty();
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && url_nonempty {
                trigger_fetch = true;
            }
            if ui
                .add_enabled_ui(url_nonempty, |ui| {
                    parchment_button(ui, "Fetch & Install", vec2(btn_w, 26.0), false)
                })
                .inner
                .clicked()
            {
                trigger_fetch = true;
            }
        });
    });
    if trigger_fetch {
        let url = menus.mods.worker.url_input.trim().to_owned();
        if !url.is_empty() {
            actions.push(Action::ImportModUrl(url));
        }
    }

    // Active progress or multi-file remote chooser card.
    match &menus.mods.worker.state {
        ModWorkerState::Idle => {}
        ModWorkerState::Busy(prog) => {
            ui.add_space(8.0);
            egui::Frame::new()
                .fill(PAPER_LINE)
                .stroke(Stroke::new(1.0, PAPER_SHADOW))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&prog.phase).strong().color(INK));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if parchment_button(ui, "Cancel", vec2(74.0, 22.0), false).clicked() {
                                actions.push(Action::CancelModImport);
                            }
                        });
                    });
                    if !prog.detail.is_empty() {
                        ui.label(RichText::new(&prog.detail).small().color(MUTED_INK));
                    }
                    ui.add_space(4.0);
                    if let Some(frac) = prog.fraction {
                        let clamped = frac.clamp(0.0, 1.0);
                        let label = if let Some(total) = prog.total_bytes {
                            format!(
                                "{} / {} ({:.0}%)",
                                format_mod_size(prog.done_bytes),
                                format_mod_size(total),
                                clamped * 100.0
                            )
                        } else {
                            format!("{:.0}%", clamped * 100.0)
                        };
                        ui.add(
                            egui::ProgressBar::new(clamped)
                                .desired_width(ui.available_width())
                                .text(label),
                        );
                    } else {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            let label = if prog.done_bytes > 0 {
                                format!("{} processed...", format_mod_size(prog.done_bytes))
                            } else {
                                "Working...".to_owned()
                            };
                            ui.label(RichText::new(label).small().color(MUTED_INK));
                        });
                    }
                });
        }
        ModWorkerState::ChooseRemoteFile(meta) => {
            ui.add_space(8.0);
            let meta = meta.clone();
            egui::Frame::new()
                .fill(PAPER_LINE)
                .stroke(Stroke::new(1.2, RED))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("Choose a file to install: {}", meta.name)).strong().color(INK));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if parchment_button(ui, "Cancel", vec2(74.0, 22.0), false).clicked() {
                                actions.push(Action::CancelModImport);
                            }
                        });
                    });
                    let mut byline = Vec::new();
                    if !meta.author.is_empty() {
                        byline.push(format!("by {}", meta.author));
                    }
                    if !meta.version.is_empty() {
                        byline.push(format!("v{}", meta.version));
                    }
                    if !meta.category.is_empty() {
                        byline.push(meta.category.clone());
                    }
                    if !byline.is_empty() {
                        ui.label(RichText::new(byline.join(" · ")).small().color(MUTED_INK));
                    }
                    if !meta.is_kiu_game && !meta.game_name.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "Note: Listed under '{}' (not Kid Icarus: Uprising). Install only if you are sure.",
                                meta.game_name
                            ))
                            .small()
                            .strong()
                            .color(Color32::from_rgb(0x9A, 0x4E, 0x00)),
                        );
                    }
                    ui.add_space(6.0);
                    for (idx, file) in meta.files.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                let size = file
                                    .size_bytes
                                    .map(|s| format!(" ({})", format_mod_size(s)))
                                    .unwrap_or_default();
                                ui.label(RichText::new(format!("{}{size}", file.filename)).color(INK));
                                if let Some(desc) = &file.description {
                                    if !desc.trim().is_empty() {
                                        ui.label(RichText::new(desc).small().color(MUTED_INK));
                                    }
                                }
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if parchment_button(ui, "Install", vec2(74.0, 24.0), true).clicked() {
                                    actions.push(Action::InstallRemoteModFile(idx));
                                }
                            });
                        });
                        ui.add_space(3.0);
                    }
                });
        }
    }

    // Built-in GameBanana Kid Icarus: Uprising browser.
    ui.add_space(8.0);
    let was_open = menus.mods.catalog_open;
    let header = egui::CollapsingHeader::new(
        RichText::new("Browse GameBanana (Kid Icarus: Uprising)").strong().color(INK),
    )
    .id_salt("kiu_mods_gb_browser")
    .default_open(false)
    .show(ui, |ui| {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!menus.mods.worker.catalog_loading, |ui| {
                if parchment_button(ui, "Refresh", vec2(84.0, 24.0), false).clicked() {
                    actions.push(Action::RefreshGameBananaCatalog);
                }
            });
            if menus.mods.worker.catalog_loading {
                ui.spinner();
                ui.label(RichText::new("Loading GameBanana mods...").small().color(MUTED_INK));
            } else if let Some(err) = &menus.mods.worker.catalog_error {
                ui.label(RichText::new(err).small().color(RED));
            } else if let Some(list) = &menus.mods.worker.catalog {
                ui.label(
                    RichText::new(format!("{} downloadable mod(s) found", list.len()))
                        .small()
                        .color(MUTED_INK),
                );
            }
        });
        if let Some(list) = menus.mods.worker.catalog.clone() {
            ui.add_space(4.0);
            if list.is_empty() {
                ui.label(RichText::new("No downloadable mods returned.").small().color(MUTED_INK));
            } else {
                for item in &list {
                    egui::Frame::new()
                        .fill(PAPER_LINE)
                        .stroke(Stroke::new(0.8, PAPER_SHADOW))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(&item.name).strong().color(INK));
                                    let mut sub = format!("by {}", item.author);
                                    if !item.category.is_empty() {
                                        sub.push_str(&format!(" · {}", item.category));
                                    }
                                    if item.likes > 0 {
                                        sub.push_str(&format!(" · {} likes", item.likes));
                                    }
                                    ui.label(RichText::new(sub).small().color(MUTED_INK));
                                });
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.add_enabled_ui(!busy, |ui| {
                                        if parchment_button(ui, "Install", vec2(74.0, 24.0), false).clicked() {
                                            actions.push(Action::ImportModUrl(item.profile_url.clone()));
                                        }
                                    });
                                });
                            });
                        });
                    ui.add_space(4.0);
                }
            }
        }
    });
    menus.mods.catalog_open = header.openness > 0.5;
    if menus.mods.catalog_open
        && !was_open
        && menus.mods.worker.catalog.is_none()
        && !menus.mods.worker.catalog_loading
    {
        actions.push(Action::RefreshGameBananaCatalog);
    }

    if let Some((is_err, msg)) = &menus.mods.notice {
        ui.add_space(6.0);
        let color = if *is_err { RED } else { Color32::from_rgb(0x1E, 0x6B, 0x3A) };
        ui.label(RichText::new(msg).small().strong().color(color));
    }

    // --- Section 2: Installed Mods & Packs ---
    ui.add_space(12.0);
    plate(ui, "INSTALLED MODS & PACKS");

    // Master texture packs switch + active counts.
    ui.horizontal_wrapped(|ui| {
        ui.add_enabled(
            settings.hardware_rasterizer,
            egui::Checkbox::new(&mut settings.texture_packs, "Enable texture packs (live hot-reload)"),
        );
        if menus.mods.active_texture_count > 0 && settings.texture_packs {
            mod_badge(
                ui,
                &format!("{} textures active", menus.mods.active_texture_count),
                Color32::from_rgb(0xDF, 0xEE, 0xE2),
                Color32::from_rgb(0x1E, 0x5B, 0x32),
            );
        }
        let r = menus.mods.active_romfs_summary;
        let romfs_total = r.replaced + r.added + r.patched + r.removed;
        if romfs_total > 0 {
            mod_badge(
                ui,
                &format!("RomFS: {romfs_total} active"),
                Color32::from_rgb(0xDE, 0xE7, 0xF5),
                Color32::from_rgb(0x1D, 0x45, 0x7A),
            );
        }
    });

    // Texture dumping, to start a texture pack from.
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut settings.dump_textures, "Dump textures")
            .on_hover_text(
                "Saves each texture the game shows as a PNG, named the way texture packs (and Azahar) expect, \
                 with a pack.json. Edit the ones you want and put them in a texture pack folder. \
                 Leave it off when you are not making a pack.",
            );
        if settings.dump_textures {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
            mod_badge(
                ui,
                &format!("{} dumped", zakuro_gpu::pack::dumped_count()),
                Color32::from_rgb(0xF3, 0xE8, 0xD2),
                Color32::from_rgb(0x6B, 0x4A, 0x14),
            );
        }
        if parchment_button(ui, "Open Dump Folder", vec2(150.0, 26.0), false).clicked() {
            actions.push(Action::OpenTextureDumpFolder);
        }
    });
    if settings.dump_textures {
        ui.label(
            RichText::new("Saved to dump/textures/<title ID>/ in the data folder. Textures already dumped are skipped.")
                .small()
                .color(MUTED_INK),
        );
    }

    // RomFS / Code pending reset banner.
    if menus.mods.worker.romfs_restart_needed {
        ui.add_space(6.0);
        egui::Frame::new()
            .fill(Color32::from_rgb(0xFB, 0xEE, 0xD7))
            .stroke(Stroke::new(1.0, Color32::from_rgb(0xC9, 0x8A, 0x2C)))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(10, 7))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("RomFS or code mods changed — reset the game to apply.")
                            .small()
                            .strong()
                            .color(Color32::from_rgb(0x7A, 0x43, 0x00)),
                    );
                    if parchment_button(ui, "Apply & Reset Game", vec2(150.0, 24.0), true).clicked() {
                        actions.push(Action::Reset);
                    }
                });
            });
    }

    // Legacy loose folder banner (backwards compatibility + 1-click migration).
    if menus.mods.loose_textures || menus.mods.loose_romfs {
        ui.add_space(6.0);
        let mut kinds = Vec::new();
        if menus.mods.loose_textures {
            kinds.push("textures/");
        }
        if menus.mods.loose_romfs {
            kinds.push("romfs/ or exefs/");
        }
        egui::Frame::new()
            .fill(PAPER_LINE)
            .stroke(Stroke::new(1.0, PAPER_SHADOW))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(10, 7))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Loose files detected in {} (still active at lowest priority).",
                            kinds.join(" & ")
                        ))
                        .small()
                        .color(INK),
                    );
                    ui.add_enabled_ui(!busy, |ui| {
                        if parchment_button(ui, "Move to Mod Library", vec2(154.0, 24.0), false).clicked() {
                            actions.push(Action::MigrateLooseMods);
                        }
                    });
                });
            });
    }

    ui.add_space(8.0);
    let mods_snapshot = menus.mods.manifest.mods.clone();
    if mods_snapshot.is_empty() {
        ui.label(
            RichText::new(
                "No managed mods installed yet. Import a .zip or folder above, paste a GameBanana link, or browse GameBanana mods.",
            )
            .small()
            .italics()
            .color(MUTED_INK),
        );
    } else {
        ui.label(
            RichText::new("Top entry has highest priority when two mods replace the same file or texture.")
                .small()
                .color(MUTED_INK),
        );
        ui.add_space(4.0);
        let count = mods_snapshot.len();
        for (idx, entry) in mods_snapshot.iter().enumerate() {
            let confirming_delete = menus.mods.worker.pending_delete_id.as_deref() == Some(entry.id.as_str());
            egui::Frame::new()
                .fill(if entry.enabled { PAPER } else { PAPER_LINE })
                .stroke(Stroke::new(1.0, PAPER_SHADOW))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let mut enabled = entry.enabled;
                        if ui.checkbox(&mut enabled, "").changed() {
                            actions.push(Action::ToggleMod(entry.id.clone(), enabled));
                        }
                        ui.vertical(|ui| {
                            ui.horizontal_wrapped(|ui| {
                                let name_color = if entry.enabled { INK } else { MUTED_INK };
                                ui.label(RichText::new(&entry.name).strong().color(name_color));
                                if entry.has_textures {
                                    mod_badge(
                                        ui,
                                        "Textures",
                                        Color32::from_rgb(0xDF, 0xEE, 0xE2),
                                        Color32::from_rgb(0x1E, 0x5B, 0x32),
                                    );
                                }
                                if entry.has_romfs {
                                    mod_badge(
                                        ui,
                                        "RomFS",
                                        Color32::from_rgb(0xDE, 0xE7, 0xF5),
                                        Color32::from_rgb(0x1D, 0x45, 0x7A),
                                    );
                                }
                                if entry.has_exefs {
                                    mod_badge(
                                        ui,
                                        "Code",
                                        Color32::from_rgb(0xF5, 0xDF, 0xE2),
                                        Color32::from_rgb(0x88, 0x20, 0x2C),
                                    );
                                }
                            });
                            let mut meta_parts = Vec::new();
                            if !entry.version.is_empty() {
                                meta_parts.push(format!("v{}", entry.version));
                            }
                            if !entry.author.is_empty() {
                                meta_parts.push(format!("by {}", entry.author));
                            }
                            if entry.file_count > 0 {
                                meta_parts.push(format!("{} files", entry.file_count));
                            }
                            if entry.size_bytes > 0 {
                                meta_parts.push(format_mod_size(entry.size_bytes));
                            }
                            if !meta_parts.is_empty() {
                                ui.label(RichText::new(meta_parts.join(" · ")).small().color(MUTED_INK));
                            }
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if confirming_delete {
                                if parchment_button(ui, "Confirm", vec2(66.0, 22.0), true).clicked() {
                                    menus.mods.worker.pending_delete_id = None;
                                    actions.push(Action::RemoveMod(entry.id.clone()));
                                }
                                if parchment_button(ui, "Keep", vec2(46.0, 22.0), false).clicked() {
                                    menus.mods.worker.pending_delete_id = None;
                                }
                            } else {
                                if parchment_button(ui, "X", vec2(26.0, 22.0), false)
                                    .on_hover_text("Remove this mod")
                                    .clicked()
                                {
                                    menus.mods.worker.pending_delete_id = Some(entry.id.clone());
                                }
                                if parchment_button(ui, "Dir", vec2(34.0, 22.0), false)
                                    .on_hover_text("Open this mod's folder")
                                    .clicked()
                                {
                                    actions.push(Action::OpenModEntryFolder(entry.id.clone()));
                                }
                                ui.add_enabled_ui(idx + 1 < count, |ui| {
                                    if parchment_button(ui, "v", vec2(24.0, 22.0), false)
                                        .on_hover_text("Lower priority")
                                        .clicked()
                                    {
                                        actions.push(Action::MoveModPriority(entry.id.clone(), 1));
                                    }
                                });
                                ui.add_enabled_ui(idx > 0, |ui| {
                                    if parchment_button(ui, "^", vec2(24.0, 22.0), false)
                                        .on_hover_text("Raise priority")
                                        .clicked()
                                    {
                                        actions.push(Action::MoveModPriority(entry.id.clone(), -1));
                                    }
                                });
                            }
                        });
                    });
                });
            ui.add_space(5.0);
        }
    }
}

fn tab_system(ui: &mut Ui, menus: &mut Menus, settings: &mut Settings, actions: &mut Vec<Action>) {
    let kiu_mode = menus.kiu_mode;
    let col_w = label_col_width(ui);
    let cw = combo_width(ui);

    plate(ui, if kiu_mode { "GAME DATA" } else { "GAMES" });
    egui::Grid::new("kiu_sys_rom")
        .num_columns(2)
        .min_col_width(col_w)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            if kiu_mode {
                row(ui, "Imported ROM", "Your decrypted USA, European, or Japanese Kid Icarus: Uprising ROM copied into app data.", |ui| {
                    ui.vertical(|ui| {
                        match &settings.rom_path {
                            Some(path) => {
                                let display = path
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| path.display().to_string());
                                ui.label(RichText::new(display).strong().color(INK))
                                    .on_hover_text(path.display().to_string());
                            }
                            None => {
                                ui.label(RichText::new("Not imported yet").color(MUTED_INK));
                            }
                        }
                        ui.add_space(4.0);
                        if parchment_button(ui, "Change ROM...", vec2(138.0, 28.0), false).clicked() {
                            actions.push(Action::ChangeRom);
                        }
                    })
                    .response
                });
                row(
                    ui,
                    "Native AOT cache",
                    "Clear and recompile the cached native AOT binary on next launch.",
                    |ui| {
                        let resp = parchment_button(ui, "Rebuild AOT Cache", vec2(158.0, 28.0), false);
                        if resp.clicked() {
                            actions.push(Action::RebuildAotCache);
                        }
                        resp
                    },
                );
            } else {
                row(ui, "Games folder", "Folder scanned for titles.", |ui| {
                    ui.horizontal(|ui| {
                        match &settings.games {
                            Some(folder) => ui.label(folder.display().to_string()),
                            None => ui.label(RichText::new("none").color(MUTED_INK)),
                        };
                        if parchment_button(ui, "Choose...", vec2(96.0, 26.0), false).clicked() {
                            actions.push(Action::ChooseFolder);
                        }
                    })
                    .response
                });
            }
        });

    ui.add_space(12.0);
    plate(ui, "STORAGE");
    draw_storage_section(ui, menus, col_w, actions);

    if kiu_mode {
        ui.add_space(12.0);
        plate(ui, "3DS SAVE DATA");
        egui::Grid::new("kiu_sys_saves")
            .num_columns(2)
            .min_col_width(col_w)
            .spacing([16.0, 8.0])
            .show(ui, |ui| {
                row(
                    ui,
                    "Import 3DS save",
                    if cfg!(target_os = "android") {
                        "Pick a save backup .zip or multi-select decrypted 00.SAV–03.SAV files (Checkpoint / Citra / Azahar / Switch). Replaces active save after backing it up to save_backups/."
                    } else {
                        "Import decrypted 00.SAV–03.SAV files, a .zip backup, or a Checkpoint / JKSM / Citra / Azahar / Switch save folder. Replaces active save after backing it up to save_backups/."
                    },
                    |ui| {
                        ui.add_enabled_ui(!menus.dialog_open, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let import_label = if cfg!(target_os = "android") {
                                    "Import .SAV / .zip..."
                                } else {
                                    "Import .SAV Files..."
                                };
                                if parchment_button(ui, import_label, vec2(158.0, 28.0), true).clicked() {
                                    actions.push(Action::ImportSaveFiles);
                                }
                                if !cfg!(target_os = "android")
                                    && parchment_button(ui, "Import Folder...", vec2(146.0, 28.0), false).clicked()
                                {
                                    actions.push(Action::ImportSaveFolder);
                                }
                            });
                        })
                        .response
                    },
                );
                row(
                    ui,
                    if cfg!(target_os = "android") { "Export backup" } else { "Backup & folder" },
                    if cfg!(target_os = "android") {
                        "Save a 3DS/Switch/PC-compatible .zip backup of your live save via Android's Save As picker."
                    } else {
                        "Export a 3DS/Switch-compatible backup or open the live save folder."
                    },
                    |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.add_enabled_ui(!menus.dialog_open, |ui| {
                                let export_label = if cfg!(target_os = "android") {
                                    "Export Backup (.zip)..."
                                } else {
                                    "Export Backup..."
                                };
                                if parchment_button(ui, export_label, vec2(158.0, 28.0), false).clicked() {
                                    actions.push(Action::ExportSave);
                                }
                            });
                            if !cfg!(target_os = "android")
                                && parchment_button(ui, "Open Save Folder", vec2(146.0, 28.0), false).clicked()
                            {
                                actions.push(Action::OpenSaveFolder);
                            }
                        })
                        .response
                    },
                );
            });
        if menus.dialog_open {
            ui.add_space(4.0);
            ui.label(RichText::new("Waiting for system file picker...").small().italics().color(MUTED_INK));
        } else if let Some((is_err, msg)) = &menus.save_notice {
            ui.add_space(4.0);
            let color = if *is_err { RED } else { Color32::from_rgb(0x1E, 0x6B, 0x3A) };
            ui.label(RichText::new(msg).small().strong().color(color));
        }

        ui.add_space(12.0);
        plate(ui, "UPDATES");
        let cur_ver = crate::updater::current_version();
        let is_beta_platform = crate::updater::is_beta_channel_platform();
        if crate::updater::is_managed_by_recomplauncher() {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("v{cur_ver}")).strong().color(INK));
                ui.label(
                    RichText::new("— RecompLauncher keeps this app up to date.")
                        .small()
                        .color(MUTED_INK),
                );
            });
        } else {
        let update_state = menus.update_state.clone();
        let busy = matches!(
            update_state,
            crate::updater::UpdateState::Checking
                | crate::updater::UpdateState::Downloading { .. }
                | crate::updater::UpdateState::Installing { .. }
        );
        let ver_badge = if cfg!(target_os = "android") {
            format!("v{cur_ver} — {} · Android Beta", kiu_common::VERSION_TAGLINE)
        } else if is_beta_platform {
            format!("v{cur_ver} — {} · Linux ARM64 Beta", kiu_common::VERSION_TAGLINE)
        } else {
            format!("v{cur_ver} — {}", kiu_common::VERSION_TAGLINE)
        };
        let updates_desc = if cfg!(target_os = "android") {
            "Check GitHub Beta Builds (beta-builds) and open the latest Android APK download."
        } else if is_beta_platform {
            "Check GitHub Beta Builds (beta-builds) and self-update in place."
        } else {
            "Check GitHub Releases (Angle-Brackets/UprisingRecompiled) and self-update in place."
        };
        egui::Grid::new("kiu_sys_updates")
            .num_columns(2)
            .min_col_width(col_w)
            .spacing([16.0, 8.0])
            .show(ui, |ui| {
                row(
                    ui,
                    "App updates",
                    updates_desc,
                    |ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(&ver_badge)
                                    .strong()
                                    .color(INK),
                            );
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                ui.add_enabled_ui(!busy, |ui| {
                                    if parchment_button(ui, "Check for Updates", vec2(146.0, 28.0), false).clicked() {
                                        actions.push(Action::CheckForUpdates);
                                    }
                                });
                                if parchment_button(ui, "Changelog", vec2(96.0, 28.0), false)
                                    .on_hover_text("View release notes and version history.")
                                    .clicked()
                                {
                                    menus.changelog_open = true;
                                }
                                match &update_state {
                                    crate::updater::UpdateState::Available(_) => {
                                        let install_label = if cfg!(target_os = "android") {
                                            "Download APK"
                                        } else {
                                            "Download & Install"
                                        };
                                        if parchment_button(ui, install_label, vec2(148.0, 28.0), true).clicked() {
                                            actions.push(Action::InstallUpdate);
                                        }
                                    }
                                    crate::updater::UpdateState::ReadyToRestart { relaunch_target: Some(_), .. } => {
                                        if parchment_button(ui, "Restart Now", vec2(120.0, 28.0), true).clicked() {
                                            actions.push(Action::RestartToUpdate);
                                        }
                                    }
                                    _ => {}
                                }
                                if cfg!(target_os = "android") {
                                    if parchment_button(ui, "Beta Builds", vec2(106.0, 28.0), false).clicked() {
                                        crate::android_bridge::open_url(crate::updater::BETA_BUILDS_PAGE_URL);
                                    }
                                }
                            });

                            ui.add_space(4.0);
                            match &update_state {
                                crate::updater::UpdateState::Idle => {
                                    ui.label(RichText::new("Not checked yet.").small().color(MUTED_INK));
                                }
                                crate::updater::UpdateState::Checking => {
                                    ui.label(RichText::new("Checking GitHub Releases...").small().italics().color(MUTED_INK));
                                }
                                crate::updater::UpdateState::UpToDate { checked_label } => {
                                    ui.label(
                                        RichText::new(checked_label)
                                            .small()
                                            .strong()
                                            .color(Color32::from_rgb(0x1E, 0x6B, 0x3A)),
                                    );
                                }
                                crate::updater::UpdateState::Available(info) => {
                                    let size_mb = info.asset_size as f64 / (1024.0 * 1024.0);
                                    let kind = if info.prerelease { "Test build" } else { "Release" };
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let (icon_rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                                        crate::menus::paint_warning_icon(ui.painter(), icon_rect.center(), 13.5, 1.0);
                                        ui.label(
                                            RichText::new(format!(
                                                "{kind} available: {} ({size_mb:.1} MiB)",
                                                info.title
                                            ))
                                            .small()
                                            .strong()
                                            .color(Color32::from_rgb(0x9A, 0x4E, 0x00)),
                                        );
                                    });
                                    if !info.notes_summary.is_empty() {
                                        ui.label(RichText::new(&info.notes_summary).small().color(MUTED_INK));
                                    }
                                }
                                crate::updater::UpdateState::Downloading { info, downloaded, total } => {
                                    let frac = if *total > 0 {
                                        (*downloaded as f32 / *total as f32).clamp(0.0, 1.0)
                                    } else {
                                        0.0
                                    };
                                    let dl_mb = *downloaded as f64 / (1024.0 * 1024.0);
                                    let tot_mb = *total as f64 / (1024.0 * 1024.0);
                                    let text = if *total > 0 {
                                        format!("Downloading {} — {dl_mb:.1} / {tot_mb:.1} MiB ({:.0}%)", info.tag, frac * 100.0)
                                    } else {
                                        format!("Downloading {} — {dl_mb:.1} MiB", info.tag)
                                    };
                                    ui.add(egui::ProgressBar::new(frac).desired_width(280.0).text(text));
                                }
                                crate::updater::UpdateState::Installing { tag } => {
                                    ui.label(
                                        RichText::new(format!("Installing {tag}..."))
                                            .small()
                                            .strong()
                                            .color(INK),
                                    );
                                }
                                crate::updater::UpdateState::ReadyToRestart { message, .. } => {
                                    ui.label(
                                        RichText::new(message)
                                            .small()
                                            .strong()
                                            .color(Color32::from_rgb(0x1E, 0x6B, 0x3A)),
                                    );
                                }
                                crate::updater::UpdateState::Failed(err) => {
                                    ui.label(RichText::new(err).small().strong().color(RED));
                                }
                            }
                        })
                        .response
                    },
                );
                row(
                    ui,
                    "Check on startup",
                    if is_beta_platform {
                        "Silently check GitHub Beta Builds a few seconds after launching."
                    } else {
                        "Silently check GitHub Releases a few seconds after launching."
                    },
                    |ui| ui.checkbox(&mut settings.check_updates_on_startup, ""),
                );
                if !is_beta_platform {
                    row(
                        ui,
                        "Include pre-release test builds",
                        "Also check snapshot / pre-release builds uploaded during testing.",
                        |ui| {
                            let resp = ui.checkbox(&mut settings.update_prereleases, "");
                            if resp.changed() && !busy {
                                actions.push(Action::CheckForUpdates);
                            }
                            resp
                        },
                    );
                }
            });
        }
    }

    ui.add_space(12.0);
    plate(ui, "DIAGNOSTICS & SUPPORT");
    egui::Grid::new("kiu_sys_diag")
        .num_columns(2)
        .min_col_width(col_w)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            let platform = if cfg!(target_os = "android") { "Android Beta" } else { "Desktop" };
            let vk_line = menus
                .vulkan_compat
                .as_ref()
                .map(|c| c.summary())
                .unwrap_or_else(|| "Not initialized".to_owned());
            row(ui, "Runtime & Vulkan", "Build target and active Vulkan compatibility path.", |ui| {
                ui.label(RichText::new(format!("{platform} · {vk_line}")).strong().color(INK))
            });
            row(ui, "Logs & report", "Export zakuro.log or copy diagnostic details for bug reports.", |ui| {
                ui.horizontal_wrapped(|ui| {
                    if parchment_button(ui, "Share / Export Log", vec2(150.0, 28.0), false).clicked() {
                        actions.push(Action::ShareDiagnosticLog);
                    }
                    if parchment_button(ui, "Copy Diagnostic Report", vec2(174.0, 28.0), false).clicked() {
                        actions.push(Action::CopyDiagnosticReport);
                    }
                })
                .response
            });
            row(
                ui,
                "Verify ROM",
                "Checks your game file against the checksums stored inside it. A damaged dump or copy can cause missing audio, crashes or glitches in some areas only.",
                |ui| rom_check_row(ui, &menus.rom_check, actions),
            );
        });

    ui.add_space(12.0);
    plate(ui, "EMULATION");
    egui::Grid::new("kiu_sys_emu")
        .num_columns(2)
        .min_col_width(col_w)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            row(
                ui,
                "Player nickname",
                "Console & Together multiplayer nickname (up to 10 characters). Applied live in Together mode.",
                |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut settings.nickname)
                            .char_limit(10)
                            .desired_width(cw)
                            .hint_text("Player"),
                    )
                },
            );
            row(
                ui,
                "Local wireless switch",
                "Enables the virtual 3DS local wireless switch so solo Together → Nearby matches against bots work without joining a room.",
                |ui| ui.checkbox(&mut settings.local_wireless, ""),
            );
            let (lang_desc, supported_langs, shown_lang) = match menus.kiu_program_id {
                Some(pid) if pid == kiu_common::KIU_USA_PROGRAM_ID => (
                    "In-game text and subtitles (USA ROM supports English, French, and Spanish with English voiceovers; German and Italian require the European release). Applies on next launch or Reset.",
                    Language::kiu_supported_for_program(Some(pid)),
                    settings.language.clamp_for_kiu_program(pid),
                ),
                Some(pid) if pid == kiu_common::KIU_JPN_PROGRAM_ID => (
                    "In-game text and subtitles (Japanese ROM uses Japanese text and voiceovers). Applies on next launch or Reset.",
                    Language::kiu_supported_for_program(Some(pid)),
                    settings.language.clamp_for_kiu_program(pid),
                ),
                Some(pid) => (
                    "In-game text and subtitles (European ROM supports English, French, German, Italian, and Spanish). Applies on next launch or Reset.",
                    Language::kiu_supported_for_program(Some(pid)),
                    settings.language.clamp_for_kiu_program(pid),
                ),
                None => (
                    "In-game text and subtitles (USA ROM supports EN/FR/ES; European ROM supports EN/FR/DE/IT/ES; Japanese ROM uses JA). Applies on next launch or Reset.",
                    Language::kiu_supported_for_program(None),
                    settings.language.clamp_for_kiu_eur(),
                ),
            };
            row(ui, "System language", lang_desc, |ui| {
                egui::ComboBox::from_id_salt("kiu_lang")
                    .width(cw)
                    .selected_text(shown_lang.name())
                    .show_ui(ui, |ui| {
                        for &language in supported_langs {
                            ui.selectable_value(&mut settings.language, language, language.name());
                        }
                    })
                    .response
            });
            row(
                ui,
                "Text font",
                "The font file the game's text is drawn with in place of the one found on this system (.ttf / .otf / .ttc). It needs Japanese, Latin letters, or both; what it lacks comes from a system font. Applies after restarting the app. Not used when a shared_font.bin dump from a console is installed.",
                |ui| font_row(ui, menus, settings, actions),
            );
            row(ui, "Camera source", "What the virtual camera sees (useful for AR Idol Cards).", |ui| {
                egui::ComboBox::from_id_salt("kiu_cam")
                    .width(cw)
                    .selected_text(settings.camera.name())
                    .show_ui(ui, |ui| {
                        for source in CameraSource::ALL {
                            ui.selectable_value(&mut settings.camera, source, source.name());
                        }
                    })
                    .response
            });
            if settings.camera == CameraSource::Picture {
                row(ui, "Camera picture", "Static image fed to the virtual camera.", |ui| {
                    ui.horizontal(|ui| {
                        match &settings.camera_picture {
                            Some(path) => ui.label(
                                path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                            ),
                            None => ui.label(RichText::new("none").color(MUTED_INK)),
                        };
                        if parchment_button(ui, "Choose...", vec2(96.0, 26.0), false).clicked() {
                            actions.push(Action::ChooseCameraPicture);
                        }
                    })
                    .response
                });
            }
            row(ui, "CPU execution", "Native AOT recompiled code runs at full speed; interpreter is for debugging only.", |ui| {
                ui.vertical(|ui| {
                    ui.radio_value(&mut settings.recompiled, true, "Native AOT recompiled code");
                    ui.radio_value(&mut settings.recompiled, false, "Interpreter only (debug)");
                })
                .response
            });
        });

    ui.add_space(6.0);
    ui.label(
        RichText::new("Language and CPU mode changes apply on next launch or Reset.")
            .small()
            .color(MUTED_INK),
    );
}

/// System → Text font: the font file chosen (or Automatic), Choose / Automatic
/// buttons, and a line on the font the game's text is drawn with this run.
fn font_row(ui: &mut Ui, menus: &Menus, settings: &mut Settings, actions: &mut Vec<Action>) -> egui::Response {
    use zakuro_core::services::shared_font::{self, FontOrigin};

    ui.vertical(|ui| {
        match &settings.font_path {
            Some(path) => {
                let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
                ui.label(RichText::new(name).strong().color(INK)).on_hover_text(path.display().to_string());
            }
            None => {
                ui.label(RichText::new("Automatic").color(MUTED_INK));
            }
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.add_enabled_ui(!menus.dialog_open, |ui| {
                if parchment_button(ui, "Choose Font...", vec2(124.0, 28.0), false).clicked() {
                    actions.push(Action::ChooseFont);
                }
            });
            if settings.font_path.is_some() && parchment_button(ui, "Use Automatic", vec2(124.0, 28.0), false).clicked() {
                settings.font_path = None;
            }
        });

        let variable = std::env::var_os(shared_font::FONT_VARIABLE).filter(|value| !value.is_empty());
        let active = shared_font::active_font();
        let (text, color) = if let Some(variable) = variable {
            (format!("{} is set ({}), which comes before this setting.", shared_font::FONT_VARIABLE, variable.to_string_lossy()), MUTED_INK)
        } else if let Some(active) = active {
            if active.requested != settings.font_path {
                ("Applies after restarting the app.".to_owned(), MUTED_INK)
            } else if settings.font_path.is_some() && active.origin != FontOrigin::Setting {
                (format!("This font could not be used (see zakuro.log), drawing with {} instead.", active.summary), Color32::from_rgb(0x9A, 0x4E, 0x00))
            } else {
                (format!("Drawing with {}.", active.summary), MUTED_INK)
            }
        } else {
            (String::new(), MUTED_INK)
        };
        if !text.is_empty() {
            ui.add_space(2.0);
            ui.label(RichText::new(text).small().color(color));
        }
    })
    .response
}

fn draw_storage_section(ui: &mut Ui, menus: &mut Menus, col_w: f32, actions: &mut Vec<Action>) {
    use crate::storage::{format_bytes, StorageMode};

    let mode = menus.storage.mode;
    let migrating = menus.storage.migration_progress.is_some();
    let busy = migrating || menus.storage.cleaning_leftover;
    let can_switch = !menus.storage.forced_by_cli && mode != StorageMode::Custom;

    let folder_hint = match (&menus.storage.data_dir, &menus.storage.settings_path) {
        (Some(data), Some(cfg)) => format!(
            "Data folder: {}\nSettings file: {}",
            data.display(),
            cfg.display()
        ),
        (Some(data), None) => format!("Data folder: {}", data.display()),
        _ => "Active storage location for game data, saves, cache, and settings.".to_owned(),
    };

    egui::Grid::new("kiu_sys_storage")
        .num_columns(2)
        .min_col_width(col_w)
        .spacing([16.0, 8.0])
        .show(ui, |ui| {
            row(
                ui,
                "Storage mode",
                "Portable / Local mode keeps all game data, saves, cache, and settings.toml in a portable/ folder next to the app.",
                |ui| {
                    let (fill, stroke_col, text_col) = if mode.is_portable() {
                        (
                            Color32::from_rgb(228, 243, 232),
                            Color32::from_rgb(0x1E, 0x6B, 0x3A),
                            Color32::from_rgb(0x18, 0x56, 0x2E),
                        )
                    } else {
                        (PAPER_LINE, PAPER_SHADOW, INK)
                    };
                    egui::Frame::new()
                        .fill(fill)
                        .stroke(Stroke::new(1.1, stroke_col))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(Margin::symmetric(9, 4))
                        .show(ui, |ui| {
                            ui.label(RichText::new(mode.label()).strong().size(12.0).color(text_col));
                        })
                        .response
                },
            );

            row(ui, "Data folder", &folder_hint, |ui| {
                ui.vertical(|ui| {
                    let path_text = menus
                        .storage
                        .data_dir
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| "Not configured".to_owned());
                    ui.add(
                        egui::Label::new(RichText::new(&path_text).size(12.0).color(INK)).wrap(),
                    )
                    .on_hover_text(&folder_hint);

                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if parchment_button(ui, "Open Folder", vec2(112.0, 28.0), false).clicked() {
                            actions.push(Action::OpenDataFolder);
                        }
                        if can_switch {
                            ui.add_enabled_ui(!busy, |ui| {
                                let (label, btn_w) = match mode {
                                    StorageMode::Standard => ("Switch to Portable / Local Mode...", 228.0),
                                    StorageMode::Portable => ("Switch to Standard Mode...", 192.0),
                                    StorageMode::Custom => ("", 0.0),
                                };
                                if parchment_button(ui, label, vec2(btn_w, 28.0), false).clicked() {
                                    let opening = !menus.storage.switch_panel_open;
                                    menus.storage.switch_panel_open = opening;
                                    if opening {
                                        menus.storage.copy_existing = true;
                                        menus.storage.cleanup_old = false;
                                        menus.storage.confirm_leftover_cleanup = false;
                                        menus.storage.notice = None;
                                        actions.push(Action::PrepareStorageSwitch);
                                    }
                                }
                            });
                        } else if menus.storage.forced_by_cli {
                            let reason = if mode == StorageMode::Custom {
                                "Set via --data for this launch."
                            } else {
                                "Forced via --portable for this launch."
                            };
                            ui.label(RichText::new(reason).small().italics().color(MUTED_INK));
                        }
                    });
                })
                .response
            });
        });

    if let Some(prog) = &menus.storage.migration_progress {
        ui.add_space(8.0);
        egui::Frame::new()
            .fill(PAPER_LINE)
            .stroke(Stroke::new(1.0, PAPER_SHADOW))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(&prog.phase_label).small().strong().color(INK));
                ui.add_space(4.0);
                let mut bar = egui::ProgressBar::new(prog.fraction())
                    .desired_width(ui.available_width())
                    .animate(true);
                if prog.total_bytes > 0 {
                    bar = bar.show_percentage();
                }
                ui.add(bar);
            });
        ui.ctx().request_repaint();
    } else if menus.storage.switch_panel_open && can_switch {
        ui.add_space(8.0);
        egui::Frame::new()
            .fill(PAPER_LINE)
            .stroke(Stroke::new(1.2, PAPER_SHADOW))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let heading = match mode {
                    StorageMode::Standard => "Switch to Portable / Local Mode",
                    StorageMode::Portable => "Switch to Standard Mode",
                    StorageMode::Custom => "",
                };
                ui.label(RichText::new(heading).strong().size(13.5).color(INK));
                ui.add_space(3.0);

                if let Some(dest) = menus.storage.destination_preview() {
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("Destination: {}", dest.display()))
                                .size(11.5)
                                .color(MUTED_INK),
                        )
                        .wrap(),
                    );
                }

                ui.add_space(6.0);
                ui.checkbox(
                    &mut menus.storage.copy_existing,
                    "Copy existing saves, ROM, settings & cache to new folder",
                );

                let cleanup_label = match mode {
                    StorageMode::Standard => "Clean up old AppData / System folder after moving",
                    StorageMode::Portable => "Clean up old Portable / Local folder after moving",
                    StorageMode::Custom => "",
                };
                ui.checkbox(&mut menus.storage.cleanup_old, cleanup_label);

                let old_path_str = menus
                    .storage
                    .data_dir
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "Unknown".to_owned());
                let size_str = if menus.storage.scanning_old_size {
                    "calculating size...".to_owned()
                } else if let Some(bytes) = menus.storage.old_folder_size {
                    format!("~{}", format_bytes(bytes))
                } else {
                    "empty".to_owned()
                };
                ui.indent("storage_old_folder_detail", |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("Old folder: {old_path_str} ({size_str})"))
                                .size(11.5)
                                .color(MUTED_INK),
                        )
                        .wrap(),
                    );
                    if menus.storage.cleanup_old {
                        ui.add(
                            egui::Label::new(
                                RichText::new(
                                    "Files are copied and verified first. Old folder is only removed after the move succeeds.",
                                )
                                .size(11.5)
                                .italics()
                                .color(MUTED_INK),
                            )
                            .wrap(),
                        );
                    } else if mode == StorageMode::Portable {
                        ui.add(
                            egui::Label::new(
                                RichText::new(
                                    "Old portable/ folder will be preserved as portable_backup/ so Standard mode stays active.",
                                )
                                .size(11.5)
                                .italics()
                                .color(MUTED_INK),
                            )
                            .wrap(),
                        );
                    }
                });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let confirm_label = if menus.storage.copy_existing {
                        "Switch & Move"
                    } else {
                        "Switch Mode"
                    };
                    if parchment_button(ui, confirm_label, vec2(132.0, 28.0), true).clicked() {
                        actions.push(Action::ConfirmStorageSwitch {
                            copy_existing: menus.storage.copy_existing,
                            cleanup_old: menus.storage.cleanup_old,
                        });
                    }
                    ui.add_space(6.0);
                    if parchment_button(ui, "Cancel", vec2(84.0, 28.0), false).clicked() {
                        menus.storage.switch_panel_open = false;
                    }
                });
            });
    } else if mode == StorageMode::Portable {
        if let Some(leftover_bytes) = menus.storage.leftover_standard_size {
            let size_label = format_bytes(leftover_bytes);
            let std_path = menus
                .storage
                .standard_data_dir
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            ui.add_space(8.0);
            egui::Frame::new()
                .fill(PAPER_LINE)
                .stroke(Stroke::new(1.0, PAPER_SHADOW))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if menus.storage.cleaning_leftover {
                        ui.label(
                            RichText::new("Cleaning up leftover AppData / System folder...")
                                .small()
                                .italics()
                                .color(MUTED_INK),
                        );
                        ui.ctx().request_repaint();
                    } else if !menus.storage.confirm_leftover_cleanup {
                        ui.horizontal_wrapped(|ui| {
                            if parchment_button(
                                ui,
                                &format!("Clean up leftover AppData folder (~{size_label})"),
                                vec2(276.0, 26.0),
                                false,
                            )
                            .on_hover_text(&std_path)
                            .clicked()
                            {
                                menus.storage.confirm_leftover_cleanup = true;
                                menus.storage.notice = None;
                            }
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&std_path).small().color(MUTED_INK),
                                )
                                .wrap(),
                            );
                        });
                    } else {
                        ui.label(
                            RichText::new(format!(
                                "Delete leftover AppData / System folder (~{size_label})?"
                            ))
                            .small()
                            .strong()
                            .color(RED),
                        );
                        ui.add(
                            egui::Label::new(RichText::new(&std_path).small().color(MUTED_INK))
                                .wrap(),
                        );
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if parchment_button(ui, "Confirm Delete", vec2(128.0, 26.0), true).clicked() {
                                menus.storage.confirm_leftover_cleanup = false;
                                actions.push(Action::CleanupLeftoverStandard);
                            }
                            ui.add_space(6.0);
                            if parchment_button(ui, "Cancel", vec2(80.0, 26.0), false).clicked() {
                                menus.storage.confirm_leftover_cleanup = false;
                            }
                        });
                    }
                });
        }
    }

    if let Some((is_err, msg)) = &menus.storage.notice {
        ui.add_space(6.0);
        let color = if *is_err {
            RED
        } else {
            Color32::from_rgb(0x1E, 0x6B, 0x3A)
        };
        ui.add(egui::Label::new(RichText::new(msg).small().strong().color(color)).wrap());
    }
}

/// A single settings row: top-aligned label on the left, control on the right, both with hover explanation.
/// the Verify ROM button, the progress of a check while it runs and what the
/// last one found.
fn rom_check_row(ui: &mut Ui, check: &crate::rom_check::RomCheckUiState, actions: &mut Vec<Action>) -> egui::Response {
    const GOOD: Color32 = Color32::from_rgb(0x1E, 0x6B, 0x3A);
    ui.vertical(|ui| {
        if check.is_busy() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            ui.horizontal(|ui| {
                let frac = check.fraction();
                ui.add(
                    egui::ProgressBar::new(frac)
                        .desired_width(220.0)
                        .text(format!("Checking... {:.0}%", frac * 100.0)),
                );
                if parchment_button(ui, "Cancel", vec2(80.0, 28.0), false).clicked() {
                    actions.push(Action::CancelVerifyRom);
                }
            });
            return;
        }
        if parchment_button(ui, "Verify ROM", vec2(120.0, 28.0), false).clicked() {
            actions.push(Action::VerifyRom);
        }
        let Some((path, outcome)) = &check.last else {
            return;
        };
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match outcome {
            Err(error) => {
                ui.label(RichText::new(error).small().strong().color(RED));
            }
            Ok(checked) if checked.report.cancelled => {
                ui.label(RichText::new("Check cancelled.").small().color(MUTED_INK));
            }
            Ok(checked) if checked.report.is_damaged() => {
                let report = &checked.report;
                ui.label(RichText::new(format!("{file} is damaged.")).small().strong().color(RED));
                for part in report.parts.iter().filter(|p| p.status == zakuro_fs::verify::Status::Bad) {
                    let line = match &part.note {
                        Some(note) => format!("{}: {note}", part.name),
                        None => format!("{}: does not match its checksum", part.name),
                    };
                    ui.label(RichText::new(line).small().color(INK));
                }
                if !report.damaged_files.is_empty() {
                    const SHOWN: usize = 6;
                    let mut files = report.damaged_files.iter().take(SHOWN).cloned().collect::<Vec<_>>().join(", ");
                    let more = report.damaged_file_count.saturating_sub(SHOWN);
                    if more > 0 {
                        files += &format!(" and {more} more");
                    }
                    ui.label(RichText::new(format!("Damaged files: {files}")).small().color(INK));
                }
                if let Some(release) = checked.release_text() {
                    ui.label(RichText::new(release).small().color(INK));
                }
                ui.label(
                    RichText::new("Dump or copy the game again, then select the new file.")
                        .small()
                        .color(MUTED_INK),
                );
            }
            Ok(checked) if checked.report.is_good() => {
                ui.label(
                    RichText::new(format!(
                        "{file} is intact: {} MiB of game data match their checksums.",
                        checked.report.checked_bytes >> 20
                    ))
                    .small()
                    .strong()
                    .color(GOOD),
                );
                if let Some(release) = checked.release_text() {
                    let official = matches!(checked.release, kiu_common::ReleaseMatch::Official(_));
                    ui.label(RichText::new(release).small().color(if official { GOOD } else { INK }));
                }
            }
            Ok(_) => {
                ui.label(
                    RichText::new(format!("{file} has no checksums to check, so it cannot be verified."))
                        .small()
                        .color(MUTED_INK),
                );
            }
        }
    })
    .response
}

fn row(ui: &mut Ui, name: &str, hint: &str, add: impl FnOnce(&mut Ui) -> egui::Response) {
    let name_rect = ui
        .with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
            ui.add_space(4.0);
            ui.label(name);
        })
        .response
        .rect;
    let resp = add(ui);
    if resp.changed() {
        if resp.dragged() {
            crate::ui_sfx::emit_slider_tick(ui.ctx());
        } else {
            crate::ui_sfx::emit(ui.ctx(), crate::ui_sfx::UiSfxKind::Click);
        }
    }
    if resp.enabled() && resp.sense.is_focusable() {
        crate::pad_nav::record_settings_row(ui.ctx(), resp.id);
    }
    row_tip(ui, name, hint, name_rect.union(resp.rect), &resp);
    ui.end_row();
}

/// Where the pointer rests on a settings row, and whether that row's hint card is up.
#[derive(Clone, Copy)]
struct RowTipHover {
    tip: egui::Id,
    since: f64,
    open: bool,
    dismissed: bool,
}

/// The hint card of a settings row. The mouse brings it up by resting anywhere on the row
/// (name or control); a controller by pressing X while the row has focus, and X again or
/// moving on puts it away.
fn row_tip(ui: &Ui, name: &str, hint: &str, zone: Rect, control: &egui::Response) {
    if hint.is_empty() {
        return;
    }
    let ctx = ui.ctx();
    let orig_zone = zone;
    let clip = ui.clip_rect();
    let zone = orig_zone.intersect(clip);
    let tip = control.id.with("kiu_row_tip");
    let control_visible = clip.contains(control.rect.center());

    // The control itself, or a widget inside the row (rows that hold a few buttons), has focus.
    let focused_in_row = ctx.memory(|m| m.focused()).filter(|&id| {
        id == control.id
            || ctx
                .read_response(id)
                .is_some_and(|r| r.layer_id == control.layer_id && orig_zone.contains(r.rect.center()))
    });
    let focused = focused_in_row.filter(|&id| {
        if id == control.id {
            control_visible
        } else {
            ctx.read_response(id)
                .is_some_and(|r| r.layer_id == control.layer_id && zone.contains(r.rect.center()))
        }
    });
    if focused_in_row.is_some() && focused.is_none() && crate::pad_nav::row_tip_pinned(ctx) == focused_in_row {
        crate::pad_nav::set_row_tip_pinned(ctx, None);
    }

    let mut pinned = focused.is_some() && crate::pad_nav::row_tip_pinned(ctx) == focused;
    if focused.is_some() && crate::pad_nav::take_row_tip_press(ctx) {
        pinned = !pinned;
        crate::pad_nav::set_row_tip_pinned(ctx, if pinned { focused } else { None });
    }

    let hovered = if crate::pad_nav::is_focus_visible(ctx) {
        ctx.data_mut(|d| d.remove::<RowTipHover>(egui::Id::new("kiu_row_tip_hover")));
        false
    } else {
        row_tip_hovered(ctx, control.layer_id, zone, tip)
    };

    let frame = ctx.cumulative_frame_nr();
    let seen_key = tip.with("seen_frame");
    let prev_frame = ctx.data_mut(|d| {
        let prev = d.get_temp::<u64>(seen_key);
        d.insert_temp(seen_key, frame);
        prev
    });
    let was_absent = prev_frame.is_none_or(|prev| frame.saturating_sub(prev) > 1);

    let shown = (pinned || hovered) && !egui::Popup::is_any_open(ctx);
    let anim_time = if !shown && was_absent {
        0.0
    } else if shown {
        0.16
    } else {
        0.11
    };
    let t = ctx.animate_bool_with_time(tip, shown, anim_time);
    let ui_opacity = ui.opacity();
    if t > 0.0 && ui_opacity > 0.0 {
        paint_row_tip(ctx, tip, name, hint, control.rect, t, shown, ui_opacity);
    }
}

/// Whether the pointer has rested on the row long enough for its hint card, as egui's own
/// tooltips do. A click puts the card away until the pointer leaves the row.
fn row_tip_hovered(ctx: &egui::Context, layer: egui::LayerId, zone: Rect, tip: egui::Id) -> bool {
    let key = egui::Id::new("kiu_row_tip_hover");
    let state: Option<RowTipHover> = ctx.data(|d| d.get_temp(key));
    if !ctx.rect_contains_pointer(layer, zone) {
        if state.is_some_and(|s| s.tip == tip) {
            ctx.data_mut(|d| d.remove::<RowTipHover>(key));
        }
        return false;
    }
    let (now, moved, scrolled, released, dragging) = ctx.input(|i| {
        (
            i.time,
            i.pointer.is_moving(),
            i.is_scrolling() || i.smooth_scroll_delta != egui::Vec2::ZERO,
            i.pointer.any_released(),
            i.pointer.is_decidedly_dragging(),
        )
    });
    let mut s = match state {
        Some(s) if s.tip == tip => s,
        _ => RowTipHover { tip, since: now, open: false, dismissed: false },
    };
    s.dismissed |= released;
    if scrolled || dragging {
        s.open = false;
        s.since = now;
    } else if !s.open && moved {
        s.since = now;
    }
    let delay = f64::from(ctx.global_style().interaction.tooltip_delay);
    if !s.open {
        if now - s.since >= delay {
            s.open = true;
        } else {
            ctx.request_repaint_after_secs((delay - (now - s.since)) as f32);
        }
    }
    ctx.data_mut(|d| d.insert_temp(key, s));
    // A widget inside the row with its own tooltip has it up: let that one speak.
    let other_tooltip = ctx.memory(|m| {
        m.areas()
            .visible_layer_ids()
            .iter()
            .any(|layer| layer.order == egui::Order::Tooltip)
    });
    s.open && !s.dismissed && !other_tooltip
}

/// Paints the parchment hint card under (or, near the bottom of the screen, over) `anchor`:
/// ink outline, hard drop shadow and a notch pointing at the control, with the row's name on a
/// slanted ink plate. `t` runs 0 to 1 as it opens: it grows out of the notch with a slight
/// overshoot while fading in, and shrinks back a little as it fades out.
fn paint_row_tip(
    ctx: &egui::Context,
    tip: egui::Id,
    name: &str,
    hint: &str,
    anchor: Rect,
    t: f32,
    opening: bool,
    ui_opacity: f32,
) {
    const CARD: Color32 = Color32::from_rgb(252, 248, 240);
    const PAD: egui::Vec2 = vec2(12.0, 10.0);
    const NOTCH_H: f32 = 7.0;
    const NOTCH_HALF_W: f32 = 8.0;
    const GAP: f32 = 2.0;
    const ROUND: f32 = 6.0;
    let (slant, plate_pad) = (4.0, 7.0);

    let layer = egui::LayerId::new(egui::Order::Tooltip, tip);
    let mut painter = ctx.layer_painter(layer);
    let screen = ctx.content_rect().shrink(8.0);
    let wrap = 320.0_f32.min(screen.width() - 2.0 * PAD.x).max(80.0);
    let header = painter.layout_no_wrap(name.to_uppercase(), FontId::proportional(10.5), Color32::WHITE);
    let body = painter.layout(hint.to_owned(), FontId::proportional(13.0), INK, wrap);
    let plate_size = header.size() + vec2(2.0 * plate_pad + slant, 4.0);
    let inner = vec2(plate_size.x.max(body.size().x), plate_size.y + 6.0 + body.size().y);
    let size = inner + 2.0 * PAD;

    // Below the control when it fits, otherwise above; always on screen.
    let fits_below = anchor.max.y + GAP + NOTCH_H + size.y <= screen.max.y;
    let below = fits_below || anchor.min.y - GAP - NOTCH_H - size.y < screen.min.y;
    let x = (anchor.min.x - 6.0).clamp(screen.min.x, (screen.max.x - size.x).max(screen.min.x));
    let raw_y = if below { anchor.max.y + GAP + NOTCH_H } else { anchor.min.y - GAP - NOTCH_H - size.y };
    let y = raw_y.clamp(screen.min.y, (screen.max.y - size.y).max(screen.min.y));
    let card = Rect::from_min_size(pos2(x, y), size);
    let notch_x = (anchor.min.x + (anchor.width() * 0.5).min(22.0))
        .clamp(card.min.x + ROUND + NOTCH_HALF_W, card.max.x - ROUND - NOTCH_HALF_W);
    let (edge, dir) = if below { (card.min.y, -1.0) } else { (card.max.y, 1.0) };
    let tip_point = pos2(notch_x, edge + dir * NOTCH_H);

    let (alpha, scale) = if opening {
        (egui::emath::easing::cubic_out(t), 0.9 + 0.1 * egui::emath::easing::back_out(t))
    } else {
        (t, 0.96 + 0.04 * t)
    };
    let slide = vec2(0.0, dir * 5.0 * (1.0 - alpha));
    ctx.set_transform_layer(
        layer,
        egui::emath::TSTransform::new(tip_point.to_vec2() * (1.0 - scale) + slide, scale),
    );
    painter.set_opacity(alpha * ui_opacity);

    painter.rect_filled(card.translate(vec2(3.0, 4.0)), ROUND, SHADOW);
    painter.rect_filled(card, ROUND, CARD);
    // The notch's base reaches a pixel into the card so the fills join without a seam.
    painter.add(Shape::convex_polygon(
        vec![
            pos2(notch_x - NOTCH_HALF_W, edge - dir),
            tip_point,
            pos2(notch_x + NOTCH_HALF_W, edge - dir),
        ],
        CARD,
        Stroke::NONE,
    ));
    painter.add(Shape::closed_line(
        tip_outline(card, ROUND, notch_x, NOTCH_HALF_W, tip_point.y, below),
        Stroke::new(1.8, INK),
    ));

    let plate = Rect::from_min_size(card.min + PAD, plate_size);
    painter.add(Shape::convex_polygon(
        vec![
            pos2(plate.min.x + slant, plate.min.y),
            plate.right_top(),
            pos2(plate.max.x - slant, plate.max.y),
            plate.left_bottom(),
        ],
        INK,
        Stroke::NONE,
    ));
    painter.galley(
        pos2(plate.min.x + plate_pad + slant / 2.0, plate.center().y - header.size().y / 2.0),
        header,
        Color32::WHITE,
    );
    painter.galley(pos2(card.min.x + PAD.x, plate.max.y + 6.0), body, INK);
}

/// Outline of a rounded card with a notch on its top (`below`) or bottom edge, clockwise.
fn tip_outline(card: Rect, round: f32, notch_x: f32, notch_half_w: f32, tip_y: f32, below: bool) -> Vec<Pos2> {
    let arc = |out: &mut Vec<Pos2>, center: Pos2, from_deg: f32| {
        for step in 0..=6 {
            let angle = (from_deg + 15.0 * step as f32).to_radians();
            out.push(center + round * vec2(angle.cos(), angle.sin()));
        }
    };
    let notch = |out: &mut Vec<Pos2>, edge: f32, sign: f32| {
        out.push(pos2(notch_x - sign * notch_half_w, edge));
        out.push(pos2(notch_x, tip_y));
        out.push(pos2(notch_x + sign * notch_half_w, edge));
    };
    let mut out = Vec::with_capacity(32);
    arc(&mut out, pos2(card.min.x + round, card.min.y + round), 180.0);
    if below {
        notch(&mut out, card.min.y, 1.0);
    }
    arc(&mut out, pos2(card.max.x - round, card.min.y + round), 270.0);
    arc(&mut out, pos2(card.max.x - round, card.max.y - round), 0.0);
    if !below {
        notch(&mut out, card.max.y, -1.0);
    }
    arc(&mut out, pos2(card.min.x + round, card.max.y - round), 90.0);
    out
}

/// Section heading: white uppercase text on a slanted black Kid Icarus plate.
fn plate(ui: &mut Ui, name: &str) {
    let (slant, pad) = (4.0, 7.0);
    let galley = ui.painter().layout_no_wrap(name.to_owned(), FontId::proportional(11.0), Color32::WHITE);
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(2.0 * pad + slant, 4.0), Sense::hover());
    let points = vec![
        pos2(rect.min.x + slant, rect.min.y),
        rect.right_top(),
        pos2(rect.max.x - slant, rect.max.y),
        rect.left_bottom(),
    ];
    ui.painter().add(Shape::convex_polygon(points, INK, Stroke::NONE));
    ui.painter()
        .galley(pos2(rect.min.x + pad + slant / 2.0, rect.center().y - galley.size().y / 2.0), galley, Color32::WHITE);
    ui.add_space(4.0);
}

/// Dark ink advice strip at the foot of the parchment card.
fn footer(ui: &mut Ui, text: &str, alpha: f32) {
    let corner = CornerRadius { nw: 0, ne: 0, sw: 8, se: 8 };
    egui::Frame::new()
        .fill(INK.gamma_multiply(alpha))
        .corner_radius(corner)
        .inner_margin(Margin::symmetric(MARGIN, 6))
        .outer_margin(Margin { left: -MARGIN, right: -MARGIN, top: 0, bottom: -MARGIN })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(text).color(Color32::WHITE).small());
            });
        });
}

/// An edit made on a built-in HUD preset, held until the player agrees that it replaces their
/// saved Custom HUD.
pub struct HudReplacePrompt {
    /// The HUD with the edit made (on Custom, with the edit as the saved layout).
    edited: HudSettings,
    /// The profiles whose saved Custom layout the edit replaces.
    modes: Vec<HudCombatMode>,
    /// The button keyboard / controller focus is on (0 Cancel, 1 Replace Custom, 2 Edit my
    /// Custom HUD instead).
    focus: usize,
    /// Focus has been put on Cancel, so a stray A / Enter changes nothing.
    focus_placed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HudReplaceChoice {
    Cancel,
    Replace,
    EditCustom,
}

/// Parchment question shown before an edit on a built-in preset replaces the saved Custom HUD.
fn draw_hud_replace_prompt(
    ctx: &egui::Context,
    prompt: &mut HudReplacePrompt,
    viewed: HudCombatMode,
) -> Option<HudReplaceChoice> {
    // An edit of the profile on screen can go to its Custom HUD instead; a copy into the
    // other profile only asks whether to replace.
    let own_profile = prompt.modes == [viewed];
    let (title, text) = if own_profile {
        ("EDIT THIS PRESET?", format!("Your changes will replace your saved Custom HUD for {}.", viewed.name()))
    } else {
        let names: Vec<&str> = prompt.modes.iter().map(|mode| mode.name()).collect();
        ("REPLACE CUSTOM HUD?", format!("This will replace your saved Custom HUD for {}.", names.join(" and ")))
    };
    let screen = ctx.content_rect();
    let width = (screen.width() - 48.0).clamp(280.0, 460.0);
    let inner_w = width - 36.0;
    let mut choice = None;
    // Buttons in order: Cancel, Replace Custom, then Edit my Custom HUD instead (if shown).
    let mut buttons: Vec<egui::Response> = Vec::with_capacity(3);
    let modal = egui::Modal::new(egui::Id::new("kiu_hud_replace_custom"))
        .frame(parchment_frame(18, 1.0))
        .backdrop_color(Color32::from_black_alpha(110))
        .show(ctx, |ui| {
            paper(ui.visuals_mut());
            ui.set_width(inner_w);
            let (title_rect, _) = ui.allocate_exact_size(vec2(inner_w, 34.0), Sense::hover());
            heavy_title(ui.painter(), title, title_rect.center().x, title_rect.min.y, 0.85);
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(text.as_str()).color(INK)).wrap());
            ui.add_space(12.0);
            let (cancel_w, replace_w, gap) = (120.0, 160.0, 10.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(((inner_w - cancel_w - replace_w - gap) * 0.5).max(0.0));
                buttons.push(parchment_button(ui, "Cancel", vec2(cancel_w, 30.0), false));
                ui.add_space(gap);
                buttons.push(parchment_button(ui, "Replace Custom", vec2(replace_w, 30.0), true));
            });
            if own_profile {
                ui.add_space(8.0);
                let edit_w = (cancel_w + replace_w + gap).min(inner_w);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(((inner_w - edit_w) * 0.5).max(0.0));
                    buttons.push(
                        parchment_button(ui, "Edit my Custom HUD instead", vec2(edit_w, 30.0), false)
                            .on_hover_text("Switch to your saved Custom HUD and leave this preset as it is."),
                    );
                });
            }
        });
    let picks = [HudReplaceChoice::Cancel, HudReplaceChoice::Replace, HudReplaceChoice::EditCustom];
    if let Some(index) = buttons.iter().position(egui::Response::clicked) {
        choice = Some(picks[index]);
    } else if modal.backdrop_response.clicked() {
        choice = Some(HudReplaceChoice::Cancel);
    }

    // Keep keyboard / controller focus on these buttons (focus starts on Cancel, so a stray
    // A / Enter changes nothing): arrows and Tab move between them and never to the page below.
    let count = buttons.len();
    let (left, right, up, down, next, prev) = ctx.input(|i| {
        let tab = i.key_pressed(egui::Key::Tab);
        (
            i.key_pressed(egui::Key::ArrowLeft),
            i.key_pressed(egui::Key::ArrowRight),
            i.key_pressed(egui::Key::ArrowUp),
            i.key_pressed(egui::Key::ArrowDown),
            tab && !i.modifiers.shift,
            tab && i.modifiers.shift,
        )
    });
    // Use `prompt.focus` as the base when stepping with Tab/Shift+Tab so egui's own
    // pass-start Tab advance doesn't cause a double step (0 -> 1 -> 2).
    let current = if next || prev {
        prompt.focus
    } else {
        buttons.iter().position(egui::Response::has_focus).unwrap_or(prompt.focus)
    }
    .min(count - 1);
    let target = if !prompt.focus_placed {
        0
    } else if right && current == 0 {
        1
    } else if left && current == 1 {
        0
    } else if down && current < 2 && count > 2 {
        2
    } else if up && current == 2 {
        0
    } else if next {
        (current + 1) % count
    } else if prev {
        (current + count - 1) % count
    } else {
        current
    };
    prompt.focus = target;
    prompt.focus_placed = true;
    if choice.is_none() {
        let target_id = buttons[target].id;
        ctx.memory_mut(|m| {
            m.move_focus(egui::FocusDirection::None);
            m.request_focus(target_id);
        });
        crate::pad_nav::record_active_dialog(ctx);
    } else {
        crate::pad_nav::clear_active_dialog(ctx);
        ctx.memory_mut(|m| {
            if let Some(focused) = m.focused() {
                if buttons.iter().any(|b| b.id == focused) {
                    m.surrender_focus(focused);
                }
            }
        });
        ctx.request_repaint();
    }
    choice
}

/// Parchment widget styling: crisp ink on white, warm gold-parchment fill on hover/active/open.
fn paper(visuals: &mut egui::Visuals) {
    visuals.override_text_color = Some(INK);
    visuals.extreme_bg_color = Color32::WHITE;
    visuals.slider_trailing_fill = true;
    visuals.selection.bg_fill = RED;
    visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    let widgets = &mut visuals.widgets;
    widgets.inactive.bg_fill = Color32::WHITE;
    widgets.inactive.weak_bg_fill = Color32::from_rgb(252, 248, 240);
    widgets.inactive.bg_stroke = Stroke::new(1.2, INK);
    widgets.inactive.fg_stroke = Stroke::new(1.5, INK);

    let hover_fill = Color32::from_rgb(248, 232, 190);
    widgets.hovered.bg_fill = hover_fill;
    widgets.hovered.weak_bg_fill = hover_fill;
    widgets.hovered.bg_stroke = Stroke::new(1.6, RED);
    widgets.hovered.fg_stroke = Stroke::new(1.6, INK);

    let active_fill = Color32::from_rgb(252, 224, 146);
    widgets.active.bg_fill = active_fill;
    widgets.active.weak_bg_fill = active_fill;
    widgets.active.bg_stroke = Stroke::new(1.8, RED);
    widgets.active.fg_stroke = Stroke::new(1.8, INK);

    let open_fill = Color32::from_rgb(250, 234, 192);
    widgets.open.bg_fill = open_fill;
    widgets.open.weak_bg_fill = open_fill;
    widgets.open.bg_stroke = Stroke::new(1.6, RED);
    widgets.open.fg_stroke = Stroke::new(1.6, INK);

    widgets.noninteractive.bg_stroke = Stroke::new(1.0, INK);
    widgets.noninteractive.fg_stroke = Stroke::new(1.0, INK);
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum MdSpan<'a> {
    Text(&'a str),
    Bold(&'a str),
    Italic(&'a str),
    Code(&'a str),
    Link { label: &'a str, url: &'a str },
}

/// Lightweight inline Markdown tokenizer supporting `**bold**`, `*italic*`,
/// `` `code` ``, and `[label](url)` links without external dependencies.
fn parse_inline_md(mut s: &str) -> Vec<MdSpan<'_>> {
    let mut out = Vec::new();
    while !s.is_empty() {
        let next_special = s.find(['*', '`', '[']);
        match next_special {
            None => {
                out.push(MdSpan::Text(s));
                break;
            }
            Some(i) if i > 0 => {
                out.push(MdSpan::Text(&s[..i]));
                s = &s[i..];
            }
            Some(_) => {
                if let Some(rest) = s.strip_prefix("**") {
                    if let Some(end) = rest.find("**") {
                        if end > 0 {
                            out.push(MdSpan::Bold(&rest[..end]));
                            s = &rest[end + 2..];
                            continue;
                        }
                    }
                } else if let Some(rest) = s.strip_prefix('*') {
                    if let Some(end) = rest.find('*') {
                        if end > 0 {
                            out.push(MdSpan::Italic(&rest[..end]));
                            s = &rest[end + 1..];
                            continue;
                        }
                    }
                } else if let Some(rest) = s.strip_prefix('`') {
                    if let Some(end) = rest.find('`') {
                        if end > 0 {
                            out.push(MdSpan::Code(&rest[..end]));
                            s = &rest[end + 1..];
                            continue;
                        }
                    }
                } else if let Some(rest) = s.strip_prefix('[') {
                    if let Some(mid) = rest.find("](") {
                        let after = &rest[mid + 2..];
                        if let Some(end) = after.find(')') {
                            let label = &rest[..mid];
                            let url = &after[..end];
                            if !label.is_empty() && !url.is_empty() {
                                out.push(MdSpan::Link { label, url });
                                s = &after[end + 1..];
                                continue;
                            }
                        }
                    }
                }
                // Literal special character when no matching closing delimiter exists.
                let ch_len = s.chars().next().map_or(1, char::len_utf8);
                out.push(MdSpan::Text(&s[..ch_len]));
                s = &s[ch_len..];
            }
        }
    }
    out
}

fn render_inline_md(ui: &mut Ui, text: &str, font_size: f32, default_color: Color32) {
    let spans = parse_inline_md(text);
    // Fast path when there are no hyperlinks: pack spans into a single wrapping LayoutJob
    // so text wraps seamlessly at word boundaries instead of breaking between widgets.
    let has_link = spans.iter().any(|sp| matches!(sp, MdSpan::Link { .. }));
    if !has_link {
        let mut job = egui::text::LayoutJob::default();
        for span in spans {
            let (slice, fmt) = match span {
                MdSpan::Text(t) => (
                    t,
                    egui::TextFormat {
                        font_id: FontId::proportional(font_size),
                        color: default_color,
                        ..Default::default()
                    },
                ),
                MdSpan::Bold(t) => (
                    t,
                    egui::TextFormat {
                        font_id: FontId::proportional(font_size),
                        color: INK,
                        // Subtle bold emphasis via warm crimson-ink contrast + heavier color.
                        extra_letter_spacing: 0.15,
                        ..Default::default()
                    },
                ),
                MdSpan::Italic(t) => (
                    t,
                    egui::TextFormat {
                        font_id: FontId::proportional(font_size),
                        italics: true,
                        color: MUTED_INK,
                        ..Default::default()
                    },
                ),
                MdSpan::Code(t) => (
                    t,
                    egui::TextFormat {
                        font_id: FontId::monospace((font_size - 0.8).max(10.0)),
                        color: Color32::from_rgb(0x6E, 0x26, 0x16),
                        background: PAPER_LINE,
                        ..Default::default()
                    },
                ),
                MdSpan::Link { label, .. } => (
                    label,
                    egui::TextFormat {
                        font_id: FontId::proportional(font_size),
                        color: RED,
                        underline: Stroke::new(1.0, RED),
                        ..Default::default()
                    },
                ),
            };
            job.append(slice, 0.0, fmt);
        }
        ui.label(job);
        return;
    }

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for span in spans {
            match span {
                MdSpan::Text(t) => {
                    ui.label(RichText::new(t).size(font_size).color(default_color));
                }
                MdSpan::Bold(t) => {
                    ui.label(RichText::new(t).size(font_size).strong().color(INK));
                }
                MdSpan::Italic(t) => {
                    ui.label(RichText::new(t).size(font_size).italics().color(MUTED_INK));
                }
                MdSpan::Code(t) => {
                    ui.label(
                        RichText::new(t)
                            .monospace()
                            .size((font_size - 0.8).max(10.0))
                            .color(Color32::from_rgb(0x6E, 0x26, 0x16))
                            .background_color(PAPER_LINE),
                    );
                }
                MdSpan::Link { label, url } => {
                    ui.hyperlink_to(RichText::new(label).size(font_size).color(RED), url);
                }
            }
        }
    });
}

fn render_markdown_changelog(ui: &mut Ui, markdown: &str) {
    let mut first_release = true;
    for raw_line in markdown.lines() {
        let trimmed = raw_line.trim_end();
        if trimmed.trim().is_empty() {
            ui.add_space(4.0);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("# ") {
            // Top-level `# Changelog` title is already in the modal banner.
            if rest.eq_ignore_ascii_case("changelog") {
                continue;
            }
            ui.label(RichText::new(rest).size(18.0).strong().color(INK));
            ui.add_space(4.0);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("## ") {
            if !first_release {
                ui.add_space(10.0);
            }
            first_release = false;
            let heading = rest.trim().trim_start_matches('[').replace("] - ", " · ").replace(']', "");
            plate(ui, &heading.to_uppercase());
            ui.add_space(4.0);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("### ") {
            ui.add_space(6.0);
            ui.label(RichText::new(rest.trim()).size(13.5).strong().color(RED));
            ui.add_space(2.0);
            continue;
        }
        if trimmed.trim() == "---" {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 2.0), Sense::hover());
            ui.painter().line_segment(
                [pos2(r.min.x, r.center().y), pos2(r.max.x, r.center().y)],
                Stroke::new(1.0, PAPER_SHADOW),
            );
            ui.add_space(4.0);
            continue;
        }
        let leading_spaces = raw_line.chars().take_while(|&c| c == ' ').count();
        let after_indent = &trimmed[leading_spaces.min(trimmed.len())..];
        if let Some(bullet) = after_indent.strip_prefix("- ").or_else(|| after_indent.strip_prefix("* ")) {
            let indent = if leading_spaces >= 2 { 20.0 } else { 6.0 };
            let glyph = if leading_spaces >= 2 { "◦" } else { "•" };
            ui.horizontal_top(|ui| {
                ui.add_space(indent);
                ui.label(RichText::new(glyph).size(12.5).strong().color(RED));
                ui.vertical(|ui| {
                    render_inline_md(ui, bullet, 12.5, INK);
                });
            });
            ui.add_space(2.0);
            continue;
        }
        render_inline_md(ui, trimmed, 12.5, MUTED_INK);
    }
}

impl Menus {
    /// Renders the parchment Changelog modal (`CHANGELOG.md`) when `self.changelog_open` is true.
    pub fn changelog_modal(&mut self, ctx: &egui::Context) {
        if !self.changelog_open {
            return;
        }
        let screen = ctx.content_rect();
        // Subtle dim scrim behind the modal so it stands out cleanly over Title Screen or Settings.
        egui::Area::new(egui::Id::new("kiu changelog scrim"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (_, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(12, 9, 7, 150));
                if resp.clicked() {
                    self.changelog_open = false;
                }
            });

        let outer_pad = 36.0_f32;
        let width = (screen.width() - outer_pad).clamp(320.0, 740.0);
        let max_height = (screen.height() - outer_pad).clamp(240.0, 600.0);
        let cur_ver = crate::updater::current_version();
        let subtitle = format!("v{cur_ver} — {}", kiu_common::VERSION_TAGLINE);
        let mut close_requested = false;

        let win_resp = egui::Window::new("kiu changelog")
            .id(egui::Id::new("kiu changelog"))
            .order(egui::Order::Foreground)
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .frame(parchment_frame(MARGIN, 1.0))
            .min_width(width)
            .max_width(width)
            .max_height(max_height)
            .show(ctx, |ui| {
                paper(ui.visuals_mut());
                ui.set_width(width - 2.0 * f32::from(MARGIN));

                let (title, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
                heavy_title(ui.painter(), "CHANGELOG", title.center().x, title.min.y, 1.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(&subtitle).size(13.0).strong().color(MUTED_INK));
                });
                ui.add_space(6.0);
                let (top_rule, _) = ui.allocate_exact_size(vec2(ui.available_width(), 2.0), Sense::hover());
                ui.painter().line_segment(
                    [
                        pos2(top_rule.min.x + 8.0, top_rule.center().y),
                        pos2(top_rule.max.x - 8.0, top_rule.center().y),
                    ],
                    Stroke::new(1.0, PAPER_SHADOW),
                );
                ui.add_space(10.0);

                let scroll_h = (max_height - 196.0).max(110.0);
                let scroll_out = egui::ScrollArea::vertical()
                    .id_salt("kiu_changelog_scroll")
                    .max_height(scroll_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let content_w = (ui.available_width() - 8.0).max(220.0);
                        ui.set_width(content_w);
                        render_markdown_changelog(ui, RAW_CHANGELOG_MD);
                        ui.add_space(8.0);
                    });
                crate::pad_nav::record_active_scroll(
                    ui.ctx(),
                    ui.layer_id(),
                    scroll_out.id,
                    scroll_out.inner_rect,
                    scroll_out.content_size,
                );

                ui.add_space(10.0);
                let (rule_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 2.0), Sense::hover());
                ui.painter().line_segment(
                    [
                        pos2(rule_rect.min.x + 8.0, rule_rect.center().y),
                        pos2(rule_rect.max.x - 8.0, rule_rect.center().y),
                    ],
                    Stroke::new(1.0, PAPER_SHADOW),
                );
                ui.add_space(10.0);

                let btn_w = 148.0_f32;
                let lead = ((ui.available_width() - btn_w) * 0.5).max(0.0);
                ui.horizontal(|ui| {
                    ui.add_space(lead);
                    if parchment_button(ui, "Close", vec2(btn_w, 34.0), false).clicked() {
                        close_requested = true;
                    }
                });
            });
        if let Some(resp) = win_resp {
            ctx.move_to_top(resp.response.layer_id);
        }

        if close_requested {
            self.changelog_open = false;
        }
    }

    /// Renders the dedicated KIU parchment Achievements modal opened from the Escape pause menu.
    #[cfg(not(target_os = "horizon"))]
    pub fn achievements_modal(
        &mut self,
        ctx: &egui::Context,
        settings: &mut Settings,
    ) -> Vec<Action> {
        let mut actions = Vec::new();
        if !self.achievements_open {
            return actions;
        }
        let before = settings.clone();
        let screen = ctx.content_rect();
        let outer_pad = 32.0_f32;
        let width = (screen.width() - outer_pad).clamp(320.0, 756.0);
        let max_height = (screen.height() - outer_pad).clamp(240.0, 610.0);
        let mut close_requested = false;

        egui::Window::new("Achievements")
            .id(egui::Id::new("kiu achievements"))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .frame(parchment_frame(MARGIN, 1.0))
            .min_width(width)
            .max_width(width)
            .max_height(max_height)
            .show(ctx, |ui| {
                paper(ui.visuals_mut());
                ui.set_width(width - 2.0 * f32::from(MARGIN));

                let (title, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
                heavy_title(ui.painter(), "ACHIEVEMENTS", title.center().x, title.min.y, 1.0);
                ui.add_space(8.0);

                let scroll_max_h = (max_height - 178.0).max(120.0);
                let scroll_min_h = scroll_max_h.min(360.0);
                let scroll_out = egui::ScrollArea::vertical()
                    .id_salt("kiu_achievements_scroll")
                    .min_scrolled_height(scroll_min_h)
                    .max_height(scroll_max_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let content_w = (ui.available_width() - 8.0).max(240.0);
                        ui.set_width(content_w);
                        tab_achievements(ui, self, settings, &mut actions);
                        ui.add_space(6.0);
                    });
                crate::pad_nav::record_active_scroll(
                    ui.ctx(),
                    ui.layer_id(),
                    scroll_out.id,
                    scroll_out.inner_rect,
                    scroll_out.content_size,
                );

                ui.add_space(10.0);
                let (rule_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 2.0), Sense::hover());
                ui.painter().line_segment(
                    [
                        pos2(rule_rect.min.x + 8.0, rule_rect.center().y),
                        pos2(rule_rect.max.x - 8.0, rule_rect.center().y),
                    ],
                    Stroke::new(1.0, PAPER_SHADOW),
                );
                ui.add_space(10.0);

                let back_w = 148.0_f32;
                let back_lead = ((ui.available_width() - back_w) * 0.5).max(0.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(back_lead);
                    if parchment_button(ui, "← Back", vec2(back_w, 32.0), false).clicked() {
                        close_requested = true;
                    }
                });
                ui.add_space(10.0);

                footer(ui, "Esc goes back.", 1.0);

                // Decorative black vines in the parchment's top corners.
                let edge = ui.min_rect().expand(f32::from(MARGIN));
                let painter = ui.painter().with_clip_rect(ctx.content_rect());
                vine(&painter, edge.min + vec2(7.0, 7.0), vec2(1.0, 0.0), vec2(0.0, 1.0), 36.0);
                vine(&painter, pos2(edge.max.x - 7.0, edge.min.y + 7.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), 36.0);
            });

        if close_requested {
            self.achievements_open = false;
        }
        if *settings != before {
            actions.push(Action::Settings);
        }
        actions
    }

    /// Renders the non-interactive top-right KIU parchment slide-out achievement toast
    /// whenever an achievement popup is animating. Never steals mouse capture or clicks.
    #[cfg(not(target_os = "horizon"))]
    pub fn achievement_toast(&mut self, ctx: &egui::Context) {
        let frame = self.achievements.toasts.tick();
        if self.achievements.toasts.is_active() {
            ctx.request_repaint();
        }
        if let Some(active) = frame {
            if active.slide > 0.001 && active.alpha > 0.005 {
                paint_achievement_toast(ctx, active, Some(&mut self.achievements.icons));
            }
        }
    }
}

#[cfg(not(target_os = "horizon"))]
mod ach_palette {
    use egui::Color32;

    /// Bright ivory card surface matching `parchment_button`'s crisp paper look.
    pub const IVORY_CARD: Color32 = Color32::from_rgb(252, 248, 240);
    /// Warm ivory parchment medallion backing (`#F6EFE2`), matching the rasterized silhouette badges.
    pub const SIL_PAPER: Color32 = Color32::from_rgb(0xF6, 0xEF, 0xE2);
    /// Locked neutral warm parchment backing (`#EFE8DB`).
    pub const SIL_LOCKED_BG: Color32 = Color32::from_rgb(0xEF, 0xE8, 0xDB);
    /// Locked soft muted parchment-gray silhouette (`#BEB5A7`).
    pub const SIL_LOCKED_FG: Color32 = Color32::from_rgb(0xBE, 0xB5, 0xA7);
    pub const RANKED_GREEN: Color32 = Color32::from_rgb(42, 134, 68);
    pub const CASUAL_SLATE: Color32 = Color32::from_rgb(122, 114, 106);
}

/// Renders an achievement's circular badge medallion: prefers the runtime-extracted
/// Pastel Duotone Wash character portrait from `{data}/cache/ach_icons/v3/` when present,
/// falling back seamlessly to [`paint_achievement_icon`].
#[cfg(not(target_os = "horizon"))]
fn paint_achievement_badge(
    ctx: &egui::Context,
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    def: &crate::achievements::AchievementDef,
    unlocked: bool,
    ranked: bool,
    alpha: f32,
    icons: Option<&mut crate::achievements::AchievementIconCache>,
) {
    let a = alpha.clamp(0.0, 1.0);
    if let (Some(badge), Some(cache)) = (def.portrait, icons) {
        if let Some(tex_id) = cache.texture_for(ctx, badge, unlocked) {
            let rect = Rect::from_center_size(center, vec2(radius * 2.0, radius * 2.0));
            let tint = if !unlocked {
                Color32::WHITE.gamma_multiply(a)
            } else if !ranked {
                // Soft muted wash for Casual unlocks while keeping the pastel silhouette graceful.
                Color32::from_rgb(228, 224, 218).gamma_multiply(a)
            } else {
                Color32::WHITE.gamma_multiply(a)
            };
            painter.image(
                tex_id,
                rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                tint,
            );
            let rim = if !unlocked {
                Stroke::new(1.1, PAPER_SHADOW.gamma_multiply(a))
            } else if ranked {
                Stroke::new(1.35, Color32::from_rgba_unmultiplied(26, 20, 18, (150.0 * a) as u8))
            } else {
                Stroke::new(1.25, ach_palette::CASUAL_SLATE.gamma_multiply(a * 0.85))
            };
            painter.circle_stroke(center, radius, rim);
            return;
        }
    }

    paint_achievement_icon(painter, center, radius, def.icon, unlocked, ranked, a);
}

/// Paints one of the 13 non-character / fallback Kid Icarus: Uprising emblems in the exact same
/// airy **flat pastel-tinted silhouette + soft radial aura** style on warm ivory parchment
/// (`#F6EFE2`, zero heavy outlines) as the runtime-extracted character silhouette badges.
#[cfg(not(target_os = "horizon"))]
fn paint_achievement_icon(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    icon: crate::achievements::AchievementIcon,
    unlocked: bool,
    ranked: bool,
    alpha: f32,
) {
    use crate::achievements::AchievementIcon;
    use ach_palette::*;

    let a = alpha.clamp(0.0, 1.0);

    // Cohesive signature pastel silhouette + soft radial aura per emblem category.
    let (sil_base, aura_base) = match icon {
        AchievementIcon::Wings => (Color32::from_rgb(0x82, 0xBC, 0xC7), Color32::from_rgb(0xD8, 0xEE, 0xF2)),
        AchievementIcon::Medusa => (Color32::from_rgb(0x94, 0x7A, 0xA6), Color32::from_rgb(0xEA, 0xE0, 0xF0)),
        AchievementIcon::Hades => (Color32::from_rgb(0xAE, 0x6B, 0x7A), Color32::from_rgb(0xF2, 0xDF, 0xE3)),
        AchievementIcon::Lightning => (Color32::from_rgb(0xC7, 0xA2, 0x62), Color32::from_rgb(0xF5, 0xEC, 0xD8)),
        AchievementIcon::ChaosRing => (Color32::from_rgb(0x98, 0x7C, 0xA6), Color32::from_rgb(0xEC, 0xE2, 0xF1)),
        AchievementIcon::Alien => (Color32::from_rgb(0xC6, 0x86, 0x6B), Color32::from_rgb(0xF5, 0xE4, 0xDC)),
        AchievementIcon::Cauldron => (Color32::from_rgb(0xA6, 0x70, 0x88), Color32::from_rgb(0xF1, 0xE2, 0xEA)),
        AchievementIcon::Crown => (Color32::from_rgb(0xBE, 0x9E, 0x60), Color32::from_rgb(0xF4, 0xEC, 0xDB)),
        AchievementIcon::Chest => (Color32::from_rgb(0xC2, 0x9A, 0x62), Color32::from_rgb(0xF5, 0xEB, 0xDA)),
        AchievementIcon::Zodiac => (Color32::from_rgb(0x76, 0x9E, 0xBC), Color32::from_rgb(0xDE, 0xEA, 0xF3)),
        AchievementIcon::Sword => (Color32::from_rgb(0x74, 0x9E, 0xA2), Color32::from_rgb(0xDF, 0xEC, 0xEE)),
        AchievementIcon::Idol => (Color32::from_rgb(0x7E, 0xB0, 0x9C), Color32::from_rgb(0xDE, 0xF0, 0xE7)),
        AchievementIcon::Heart => (Color32::from_rgb(0xC4, 0x78, 0x82), Color32::from_rgb(0xF5, 0xE2, 0xE5)),
    };

    let disc_fill = if unlocked { SIL_PAPER } else { SIL_LOCKED_BG }.gamma_multiply(a);
    painter.circle_filled(center, radius, disc_fill);

    // Subtle multi-stop radial pastel aura wash behind the silhouette.
    let aura_col = if unlocked {
        if ranked {
            aura_base
        } else {
            Color32::from_rgb(0xEC, 0xE6, 0xDC)
        }
    } else {
        Color32::from_rgb(0xF6, 0xF1, 0xE7)
    };
    let aura_center = pos2(center.x, center.y + radius * 0.05);
    for &(scale, weight) in &[(0.92f32, 0.24f32), (0.72, 0.34), (0.50, 0.36)] {
        painter.circle_filled(
            aura_center,
            radius * scale,
            Color32::from_rgba_unmultiplied(
                aura_col.r(),
                aura_col.g(),
                aura_col.b(),
                (weight * 255.0 * a) as u8,
            ),
        );
    }

    // Pure flat pastel silhouette fill (slightly softened for Casual, muted parchment-gray for Locked).
    let sil = if !unlocked {
        SIL_LOCKED_FG.gamma_multiply(a)
    } else if !ranked {
        Color32::from_rgb(
            ((u16::from(sil_base.r()) * 2 + 178) / 3) as u8,
            ((u16::from(sil_base.g()) * 2 + 172) / 3) as u8,
            ((u16::from(sil_base.b()) * 2 + 164) / 3) as u8,
        )
        .gamma_multiply(a)
    } else {
        sil_base.gamma_multiply(a)
    };
    // Subtle lighter pastel accent (for delicate negative-space cutouts that read cleanly at 40px).
    let cutout = if unlocked {
        Color32::from_rgb(
            ((u16::from(aura_col.r()) + u16::from(SIL_PAPER.r())) / 2) as u8,
            ((u16::from(aura_col.g()) + u16::from(SIL_PAPER.g())) / 2) as u8,
            ((u16::from(aura_col.b()) + u16::from(SIL_PAPER.b())) / 2) as u8,
        )
        .gamma_multiply(a)
    } else {
        SIL_LOCKED_BG.gamma_multiply(a)
    };

    let r = radius * 0.62;

    match icon {
        AchievementIcon::Wings => {
            // Sweeping flat angel wing pair silhouette
            let left_wing = vec![
                pos2(center.x - r * 0.10, center.y + r * 0.14),
                pos2(center.x - r * 0.98, center.y - r * 0.46),
                pos2(center.x - r * 0.84, center.y + r * 0.14),
                pos2(center.x - r * 0.54, center.y + r * 0.48),
                pos2(center.x - r * 0.10, center.y + r * 0.36),
            ];
            let right_wing = vec![
                pos2(center.x + r * 0.10, center.y + r * 0.14),
                pos2(center.x + r * 0.98, center.y - r * 0.46),
                pos2(center.x + r * 0.84, center.y + r * 0.14),
                pos2(center.x + r * 0.54, center.y + r * 0.48),
                pos2(center.x + r * 0.10, center.y + r * 0.36),
            ];
            painter.add(Shape::convex_polygon(left_wing, sil, Stroke::NONE));
            painter.add(Shape::convex_polygon(right_wing, sil, Stroke::NONE));
            painter.circle_filled(pos2(center.x, center.y + r * 0.16), r * 0.22, sil);
        }
        AchievementIcon::Medusa => {
            // Flat Gorgon crown + almond eye silhouette with clean negative-space slit
            let crown_l = vec![
                pos2(center.x - r * 0.66, center.y - r * 0.22),
                pos2(center.x - r * 0.54, center.y - r * 0.86),
                pos2(center.x - r * 0.10, center.y - r * 0.22),
            ];
            let crown_m = vec![
                pos2(center.x - r * 0.28, center.y - r * 0.22),
                pos2(center.x, center.y - r * 0.96),
                pos2(center.x + r * 0.28, center.y - r * 0.22),
            ];
            let crown_r = vec![
                pos2(center.x + r * 0.10, center.y - r * 0.22),
                pos2(center.x + r * 0.54, center.y - r * 0.86),
                pos2(center.x + r * 0.66, center.y - r * 0.22),
            ];
            painter.add(Shape::convex_polygon(crown_l, sil, Stroke::NONE));
            painter.add(Shape::convex_polygon(crown_m, sil, Stroke::NONE));
            painter.add(Shape::convex_polygon(crown_r, sil, Stroke::NONE));
            let eye = vec![
                pos2(center.x - r * 0.86, center.y + r * 0.24),
                pos2(center.x - r * 0.36, center.y - r * 0.16),
                pos2(center.x + r * 0.36, center.y - r * 0.16),
                pos2(center.x + r * 0.86, center.y + r * 0.24),
                pos2(center.x + r * 0.36, center.y + r * 0.64),
                pos2(center.x - r * 0.36, center.y + r * 0.64),
            ];
            painter.add(Shape::convex_polygon(eye, sil, Stroke::NONE));
            let slit = vec![
                pos2(center.x, center.y - r * 0.04),
                pos2(center.x + r * 0.13, center.y + r * 0.24),
                pos2(center.x, center.y + r * 0.52),
                pos2(center.x - r * 0.13, center.y + r * 0.24),
            ];
            painter.add(Shape::convex_polygon(slit, cutout, Stroke::NONE));
        }
        AchievementIcon::Hades => {
            // Flat underworld horns framing a rising flame silhouette
            let horn_l = vec![
                pos2(center.x - r * 0.30, center.y + r * 0.34),
                pos2(center.x - r * 0.92, center.y - r * 0.08),
                pos2(center.x - r * 0.66, center.y - r * 0.86),
                pos2(center.x - r * 0.50, center.y - r * 0.18),
                pos2(center.x - r * 0.18, center.y + r * 0.10),
            ];
            let horn_r = vec![
                pos2(center.x + r * 0.30, center.y + r * 0.34),
                pos2(center.x + r * 0.92, center.y - r * 0.08),
                pos2(center.x + r * 0.66, center.y - r * 0.86),
                pos2(center.x + r * 0.50, center.y - r * 0.18),
                pos2(center.x + r * 0.18, center.y + r * 0.10),
            ];
            painter.add(Shape::convex_polygon(horn_l, sil, Stroke::NONE));
            painter.add(Shape::convex_polygon(horn_r, sil, Stroke::NONE));
            let flame = vec![
                pos2(center.x, center.y - r * 0.92),
                pos2(center.x + r * 0.52, center.y + r * 0.12),
                pos2(center.x + r * 0.30, center.y + r * 0.78),
                pos2(center.x - r * 0.30, center.y + r * 0.78),
                pos2(center.x - r * 0.52, center.y + r * 0.12),
            ];
            painter.add(Shape::convex_polygon(flame, sil, Stroke::NONE));
        }
        AchievementIcon::Lightning => {
            // Pure flat thunderbolt silhouette
            let bolt_top = vec![
                pos2(center.x + r * 0.22, center.y - r * 0.94),
                pos2(center.x - r * 0.54, center.y + r * 0.10),
                pos2(center.x + r * 0.10, center.y + r * 0.10),
                pos2(center.x + r * 0.44, center.y - r * 0.34),
            ];
            let bolt_bot = vec![
                pos2(center.x - r * 0.06, center.y - r * 0.08),
                pos2(center.x + r * 0.56, center.y - r * 0.08),
                pos2(center.x - r * 0.24, center.y + r * 0.96),
                pos2(center.x - r * 0.06, center.y + r * 0.16),
            ];
            painter.add(Shape::convex_polygon(bolt_top, sil, Stroke::NONE));
            painter.add(Shape::convex_polygon(bolt_bot, sil, Stroke::NONE));
        }
        AchievementIcon::ChaosRing => {
            // Flat Ring of Chaos silhouette crowned with a faceted diamond
            let ring_c = pos2(center.x, center.y + r * 0.18);
            painter.circle_stroke(ring_c, r * 0.60, Stroke::new(r * 0.26, sil));
            let gem = vec![
                pos2(center.x, center.y - r * 0.94),
                pos2(center.x + r * 0.34, center.y - r * 0.54),
                pos2(center.x, center.y - r * 0.22),
                pos2(center.x - r * 0.34, center.y - r * 0.54),
            ];
            painter.add(Shape::convex_polygon(gem, sil, Stroke::NONE));
        }
        AchievementIcon::Alien => {
            // Flat Aurum hex crystal silhouette with clean negative-space core
            let hex = vec![
                pos2(center.x, center.y - r * 0.92),
                pos2(center.x + r * 0.80, center.y - r * 0.34),
                pos2(center.x + r * 0.80, center.y + r * 0.34),
                pos2(center.x, center.y + r * 0.92),
                pos2(center.x - r * 0.80, center.y + r * 0.34),
                pos2(center.x - r * 0.80, center.y - r * 0.34),
            ];
            painter.add(Shape::convex_polygon(hex, sil, Stroke::NONE));
            let inner = vec![
                pos2(center.x, center.y - r * 0.44),
                pos2(center.x + r * 0.40, center.y),
                pos2(center.x, center.y + r * 0.44),
                pos2(center.x - r * 0.40, center.y),
            ];
            painter.add(Shape::convex_polygon(inner, cutout, Stroke::NONE));
            painter.circle_filled(center, r * 0.18, sil);
        }
        AchievementIcon::Cauldron => {
            // Flat Fiend's Cauldron silhouette (flames + pot + rim with clean separation gap)
            let flame = vec![
                pos2(center.x - r * 0.50, center.y - r * 0.14),
                pos2(center.x - r * 0.36, center.y - r * 0.68),
                pos2(center.x, center.y - r * 0.96),
                pos2(center.x + r * 0.36, center.y - r * 0.68),
                pos2(center.x + r * 0.50, center.y - r * 0.14),
            ];
            painter.add(Shape::convex_polygon(flame, sil, Stroke::NONE));
            let inner_cut = vec![
                pos2(center.x - r * 0.18, center.y - r * 0.14),
                pos2(center.x, center.y - r * 0.52),
                pos2(center.x + r * 0.18, center.y - r * 0.14),
            ];
            painter.add(Shape::convex_polygon(inner_cut, cutout, Stroke::NONE));
            let pot_c = pos2(center.x, center.y + r * 0.34);
            painter.circle_filled(pot_c, r * 0.56, sil);
            let rim = Rect::from_center_size(pos2(center.x, center.y - r * 0.04), vec2(r * 1.46, r * 0.22));
            painter.rect_filled(rim, CornerRadius::same(3), sil);
        }
        AchievementIcon::Crown => {
            // Pure flat 3-peak Skyworld crown silhouette
            let base = Rect::from_min_max(
                pos2(center.x - r * 0.76, center.y + r * 0.24),
                pos2(center.x + r * 0.76, center.y + r * 0.66),
            );
            let peak_l = vec![
                pos2(center.x - r * 0.76, center.y + r * 0.30),
                pos2(center.x - r * 0.86, center.y - r * 0.52),
                pos2(center.x - r * 0.18, center.y + r * 0.30),
            ];
            let peak_r = vec![
                pos2(center.x + r * 0.18, center.y + r * 0.30),
                pos2(center.x + r * 0.86, center.y - r * 0.52),
                pos2(center.x + r * 0.76, center.y + r * 0.30),
            ];
            let peak_m = vec![
                pos2(center.x - r * 0.46, center.y + r * 0.32),
                pos2(center.x, center.y - r * 0.82),
                pos2(center.x + r * 0.46, center.y + r * 0.32),
            ];
            painter.add(Shape::convex_polygon(peak_l, sil, Stroke::NONE));
            painter.add(Shape::convex_polygon(peak_r, sil, Stroke::NONE));
            painter.add(Shape::convex_polygon(peak_m, sil, Stroke::NONE));
            painter.rect_filled(base, CornerRadius::same(3), sil);
            painter.circle_filled(pos2(center.x, center.y + r * 0.45), r * 0.11, cutout);
        }
        AchievementIcon::Chest => {
            // Flat Treasure Hunt chest silhouette with clean negative-space lid seam & clasp
            let box_rect = Rect::from_min_max(
                pos2(center.x - r * 0.78, center.y - r * 0.02),
                pos2(center.x + r * 0.78, center.y + r * 0.68),
            );
            let lid_rect = Rect::from_min_max(
                pos2(center.x - r * 0.84, center.y - r * 0.64),
                pos2(center.x + r * 0.84, center.y - r * 0.12),
            );
            painter.rect_filled(box_rect, CornerRadius::same(3), sil);
            painter.rect_filled(lid_rect, CornerRadius { nw: 7, ne: 7, sw: 1, se: 1 }, sil);
            let clasp_bg = Rect::from_center_size(pos2(center.x, center.y - r * 0.06), vec2(r * 0.40, r * 0.44));
            painter.rect_filled(clasp_bg, CornerRadius::same(3), cutout);
            let clasp_in = Rect::from_center_size(pos2(center.x, center.y - r * 0.06), vec2(r * 0.22, r * 0.26));
            painter.rect_filled(clasp_in, CornerRadius::same(2), sil);
        }
        AchievementIcon::Zodiac => {
            // Flat celestial compass star silhouette
            let diag = r * 0.56;
            painter.line_segment(
                [pos2(center.x - diag, center.y - diag), pos2(center.x + diag, center.y + diag)],
                Stroke::new(2.0, sil),
            );
            painter.line_segment(
                [pos2(center.x - diag, center.y + diag), pos2(center.x + diag, center.y - diag)],
                Stroke::new(2.0, sil),
            );
            let star_v = vec![
                pos2(center.x, center.y - r * 0.96),
                pos2(center.x + r * 0.26, center.y),
                pos2(center.x, center.y + r * 0.96),
                pos2(center.x - r * 0.26, center.y),
            ];
            let star_h = vec![
                pos2(center.x - r * 0.96, center.y),
                pos2(center.x, center.y - r * 0.26),
                pos2(center.x + r * 0.96, center.y),
                pos2(center.x, center.y + r * 0.26),
            ];
            painter.add(Shape::convex_polygon(star_v, sil, Stroke::NONE));
            painter.add(Shape::convex_polygon(star_h, sil, Stroke::NONE));
            painter.circle_filled(center, r * 0.16, cutout);
        }
        AchievementIcon::Sword => {
            // Pure flat diagonal blade + crossguard + pommel silhouette
            let blade = vec![
                pos2(center.x + r * 0.88, center.y - r * 0.88),
                pos2(center.x + r * 0.56, center.y - r * 0.18),
                pos2(center.x - r * 0.14, center.y + r * 0.44),
                pos2(center.x - r * 0.44, center.y + r * 0.14),
                pos2(center.x + r * 0.18, center.y - r * 0.56),
            ];
            painter.add(Shape::convex_polygon(blade, sil, Stroke::NONE));
            painter.line_segment(
                [pos2(center.x - r * 0.64, center.y - r * 0.04), pos2(center.x + r * 0.04, center.y + r * 0.64)],
                Stroke::new(3.4, sil),
            );
            painter.line_segment(
                [pos2(center.x - r * 0.34, center.y + r * 0.34), pos2(center.x - r * 0.72, center.y + r * 0.72)],
                Stroke::new(3.0, sil),
            );
            painter.circle_filled(pos2(center.x - r * 0.74, center.y + r * 0.74), r * 0.18, sil);
        }
        AchievementIcon::Idol => {
            // Pure flat Skyworld pedestal + figurine bust silhouette
            let ped = Rect::from_min_max(
                pos2(center.x - r * 0.72, center.y + r * 0.46),
                pos2(center.x + r * 0.72, center.y + r * 0.80),
            );
            let torso = vec![
                pos2(center.x - r * 0.48, center.y + r * 0.38),
                pos2(center.x - r * 0.34, center.y - r * 0.10),
                pos2(center.x + r * 0.34, center.y - r * 0.10),
                pos2(center.x + r * 0.48, center.y + r * 0.38),
            ];
            painter.add(Shape::convex_polygon(torso, sil, Stroke::NONE));
            painter.circle_filled(pos2(center.x, center.y - r * 0.44), r * 0.32, sil);
            painter.rect_filled(ped, CornerRadius::same(2), sil);
        }
        AchievementIcon::Heart => {
            // Pure flat Kid Icarus Heart silhouette
            let top_l = pos2(center.x - r * 0.38, center.y - r * 0.24);
            let top_r = pos2(center.x + r * 0.38, center.y - r * 0.24);
            painter.circle_filled(top_l, r * 0.44, sil);
            painter.circle_filled(top_r, r * 0.44, sil);
            let tri = vec![
                pos2(center.x - r * 0.80, center.y - r * 0.08),
                pos2(center.x + r * 0.80, center.y - r * 0.08),
                pos2(center.x, center.y + r * 0.86),
            ];
            painter.add(Shape::convex_polygon(tri, sil, Stroke::NONE));
        }
    }

    let rim = if !unlocked {
        Stroke::new(1.1, PAPER_SHADOW.gamma_multiply(a))
    } else if ranked {
        Stroke::new(1.35, Color32::from_rgba_unmultiplied(26, 20, 18, (150.0 * a) as u8))
    } else {
        Stroke::new(1.25, CASUAL_SLATE.gamma_multiply(a * 0.85))
    };
    painter.circle_stroke(center, radius, rim);
}

/// Paints the top-right KIU parchment slide-out toast using our exact Settings visual language
/// (`PAPER` + `INK` border + `RED`/`ORANGE` accents + `vine()` corner flourish).
#[cfg(not(target_os = "horizon"))]
pub fn paint_achievement_toast(
    ctx: &egui::Context,
    frame: crate::achievements::ActiveToastFrame,
    mut icons: Option<&mut crate::achievements::AchievementIconCache>,
) {
    use ach_palette::*;

    let screen = ctx.content_rect();
    let a = frame.alpha.clamp(0.0, 1.0);
    let toast_w = (screen.width() - 28.0).clamp(248.0, 368.0);
    let toast_h = 86.0_f32;
    let margin_top = 16.0_f32;
    let margin_right = 16.0_f32;
    // Slide cleanly all the way past the right viewport edge (including drop shadow)
    // using a direct foreground layer painter so egui's Area clamping never pins it.
    let slide_offset = (toast_w + margin_right + 14.0) * (1.0 - frame.slide.clamp(0.0, 1.0));
    let origin = pos2(
        screen.max.x - toast_w - margin_right + slide_offset,
        screen.min.y + margin_top,
    );
    let rect = Rect::from_min_size(origin, vec2(toast_w, toast_h));
    if rect.min.x >= screen.max.x + 8.0 {
        return;
    }

    let painter = ctx
        .layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("kiu_achievement_toast"),
        ))
        .with_clip_rect(screen);
    let round = CornerRadius::same(8);
    let ranked = frame.entry.ranked;

    // Crisp offset drop shadow matching `parchment_frame`
    painter.rect_filled(
        rect.translate(vec2(3.0, 4.0)),
        round,
        Color32::from_rgba_unmultiplied(0, 0, 0, (110.0 * a) as u8),
    );

    // Bright ivory PAPER body
    painter.rect_filled(rect, round, PAPER.gamma_multiply(a));

    // Left KIU crimson ribbon bar (muted slate for Casual)
    let accent = if ranked { RED } else { CASUAL_SLATE }.gamma_multiply(a);
    let stripe = Rect::from_min_max(rect.min, pos2(rect.min.x + 7.0, rect.max.y));
    painter.rect_filled(
        stripe,
        CornerRadius { nw: 8, ne: 0, sw: 8, se: 0 },
        accent,
    );
    painter.line_segment(
        [pos2(rect.min.x + 7.0, rect.min.y + 1.0), pos2(rect.min.x + 7.0, rect.max.y - 1.0)],
        Stroke::new(1.2, INK.gamma_multiply(a)),
    );

    // Crisp 2px INK outer border
    painter.rect_stroke(rect, round, Stroke::new(2.0, INK.gamma_multiply(a)), StrokeKind::Inside);

    // KIU black ink corner scroll flourish (`vine`) in the top-right corner
    let vine_clip = rect.shrink(2.0).intersect(screen);
    if vine_clip.is_positive() {
        let vine_painter = painter.with_clip_rect(vine_clip);
        vine(
            &vine_painter,
            pos2(rect.max.x - 6.0, rect.min.y + 6.0),
            vec2(-1.0, 0.0),
            vec2(0.0, 1.0),
            24.0,
        );
    }

    // Left character portrait stamp (or fallback storybook emblem) + INK-bordered points pill
    let med_center = pos2(rect.min.x + 44.0, rect.min.y + 34.0);
    paint_achievement_badge(
        ctx,
        &painter,
        med_center,
        22.0,
        frame.entry.def,
        true,
        ranked,
        a,
        icons.as_deref_mut(),
    );

    let pts_text = format!("+{} PTS", frame.entry.def.points);
    let pts_galley = painter.layout_no_wrap(
        pts_text,
        FontId::proportional(10.5),
        Color32::WHITE.gamma_multiply(a),
    );
    let pill_w = (pts_galley.size().x + 12.0).max(48.0);
    let pill_h = 16.5_f32;
    let pill_rect = Rect::from_center_size(
        pos2(med_center.x, rect.max.y - 16.5),
        vec2(pill_w, pill_h),
    );
    painter.rect_filled(pill_rect, CornerRadius::same(8), accent);
    painter.rect_stroke(
        pill_rect,
        CornerRadius::same(8),
        Stroke::new(1.2, INK.gamma_multiply(a)),
        StrokeKind::Inside,
    );
    painter.galley(
        pill_rect.center() - pts_galley.size() * 0.5,
        pts_galley,
        Color32::WHITE.gamma_multiply(a),
    );

    // Right text stack
    let text_x = rect.min.x + 80.0;
    let text_max_w = (rect.max.x - text_x - 22.0).max(120.0);

    let eyebrow = if ranked {
        "ACHIEVEMENT UNLOCKED"
    } else {
        "ACHIEVEMENT UNLOCKED  ·  CASUAL"
    };
    painter.text(
        pos2(text_x, rect.min.y + 13.0),
        Align2::LEFT_TOP,
        eyebrow,
        FontId::proportional(10.0),
        if ranked { RED } else { MUTED_INK }.gamma_multiply(a),
    );

    let title_galley = painter.layout(
        frame.entry.def.title.to_owned(),
        FontId::proportional(15.5),
        INK.gamma_multiply(a),
        text_max_w,
    );
    painter.galley(
        pos2(text_x, rect.min.y + 27.0),
        title_galley,
        INK.gamma_multiply(a),
    );

    let desc_galley = painter.layout(
        frame.entry.def.description.to_owned(),
        FontId::proportional(11.5),
        MUTED_INK.gamma_multiply(a),
        text_max_w,
    );
    let desc_clip = Rect::from_min_max(
        pos2(text_x, rect.min.y + 47.0),
        pos2(rect.max.x - 14.0, rect.max.y - 8.0),
    )
    .intersect(screen);
    if desc_clip.is_positive() {
        painter.with_clip_rect(desc_clip).galley(
            pos2(text_x, rect.min.y + 48.5),
            desc_galley,
            MUTED_INK.gamma_multiply(a),
        );
    }
}

#[cfg(not(target_os = "horizon"))]
fn format_casual_reason(reason: &str) -> &'static str {
    match reason {
        "cheats" => "Cheats",
        "save_state" => "Save State",
        _ => "Casual",
    }
}

#[cfg(not(target_os = "horizon"))]
fn paint_kiu_progress_bar(
    ui: &mut Ui,
    fraction: f32,
    height: f32,
    fill_color: Color32,
) {
    let w = ui.available_width().max(80.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
    let painter = ui.painter();
    let round = CornerRadius::same((height * 0.5).round() as u8);
    painter.rect_filled(rect, round, PAPER_LINE);
    let frac = fraction.clamp(0.0, 1.0);
    if frac > 0.001 {
        let fill_w = (rect.width() * frac).max(height.min(rect.width()));
        let fill_rect = Rect::from_min_size(rect.min, vec2(fill_w, rect.height()));
        painter.rect_filled(fill_rect, round, fill_color);
        let gloss = Rect::from_min_size(
            pos2(fill_rect.min.x + 2.0, fill_rect.min.y + 1.5),
            vec2((fill_rect.width() - 4.0).max(0.0), (rect.height() * 0.35).max(1.5)),
        );
        painter.rect_filled(
            gloss,
            CornerRadius::same(2),
            Color32::from_rgba_unmultiplied(255, 255, 255, 85),
        );
    }
    painter.rect_stroke(rect, round, Stroke::new(1.2, INK), StrokeKind::Inside);
}

#[cfg(not(target_os = "horizon"))]
fn tab_achievements(
    ui: &mut Ui,
    menus: &mut Menus,
    settings: &mut Settings,
    actions: &mut Vec<Action>,
) {
    use crate::achievements::{
        format_commas, format_unix_date, AchievementFilter, CATALOG,
    };
    use ach_palette::*;

    let revealed = menus.achievements.store.post_ch9_revealed();
    let unlocked_cnt = menus.achievements.store.unlocked_count();
    let total_cnt = menus.achievements.store.visible_total_count();
    let unlocked_pts = menus.achievements.store.unlocked_points();
    let max_pts = menus.achievements.store.visible_total_points();
    let pct = if total_cnt > 0 {
        unlocked_cnt as f32 / total_cnt as f32
    } else {
        0.0
    };
    let session_casual = menus.achievements.store.session_casual().map(str::to_owned);
    let rl_connected = menus.achievements.rl_connected;

    // 1. Summary Header Card (crisp bright ivory + INK border matching KIU Settings)
    egui::Frame::new()
        .fill(IVORY_CARD)
        .stroke(Stroke::new(1.5, INK))
        .corner_radius(7)
        .inner_margin(Margin::symmetric(14, 11))
        .shadow(egui::Shadow {
            offset: [0, 2],
            blur: 0,
            spread: 0,
            color: PAPER_SHADOW,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width().max(220.0));

            // Top row: Unlock count + ORANGE/INK points pill + Ranked/Casual session badge
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                ui.label(
                    RichText::new(format!("{unlocked_cnt} / {total_cnt} Unlocked"))
                        .size(15.5)
                        .strong()
                        .color(INK),
                );

                // Points pill (KIU ORANGE fill + INK border + INK text)
                egui::Frame::new()
                    .fill(ORANGE)
                    .stroke(Stroke::new(1.2, INK))
                    .corner_radius(10)
                    .inner_margin(Margin::symmetric(9, 2))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} / {} PTS",
                                format_commas(u64::from(unlocked_pts)),
                                format_commas(u64::from(max_pts)),
                            ))
                            .size(11.5)
                            .strong()
                            .color(INK),
                        );
                    });

                // Session Ranked / Casual badge
                let (badge_fill, badge_text, badge_tip) = match session_casual.as_deref() {
                    None => (
                        RANKED_GREEN,
                        "★ RANKED SESSION".to_owned(),
                        "Clean session — achievements unlock as Ranked and high scores submit to Ranked leaderboards.",
                    ),
                    Some(reason) => (
                        CASUAL_SLATE,
                        format!("CASUAL · {}", format_casual_reason(reason)),
                        "Achievements still unlock and save locally as Casual. Relaunch cleanly without cheats or save-state loads for a fresh Ranked session.",
                    ),
                };
                egui::Frame::new()
                    .fill(badge_fill)
                    .stroke(Stroke::new(1.2, INK))
                    .corner_radius(10)
                    .inner_margin(Margin::symmetric(9, 2))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(badge_text)
                                .size(11.0)
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .on_hover_text(badge_tip);
                    });

                if rl_connected {
                    egui::Frame::new()
                        .fill(PAPER)
                        .stroke(Stroke::new(1.1, INK))
                        .corner_radius(10)
                        .inner_margin(Margin::symmetric(8, 2))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new("RecompLauncher Linked")
                                    .size(10.5)
                                    .strong()
                                    .color(INK),
                            );
                        });
                }
            });

            ui.add_space(7.0);
            paint_kiu_progress_bar(ui, pct, 11.0, RED);
            ui.add_space(9.0);

            // Bottom row: Popups segmented control + Test Popup button
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                ui.label(
                    RichText::new("Popups:")
                        .size(12.5)
                        .strong()
                        .color(INK),
                )
                .on_hover_text(
                    "Auto shows in-app parchment popups standalone and defers to RecompLauncher's overlay when launched through RecompLauncher.",
                );

                for mode in AchievementPopupMode::ALL {
                    let active = settings.achievement_popups == mode;
                    let tip = match mode {
                        AchievementPopupMode::Auto => {
                            "Show in-app parchment popups standalone; suppress automatically when RecompLauncher is connected."
                        }
                        AchievementPopupMode::Always => "Always show the in-app parchment popup.",
                        AchievementPopupMode::Off => {
                            "Disable in-app popups (achievements still unlock and save silently)."
                        }
                    };
                    if parchment_button(ui, mode.name(), vec2(64.0, 26.0), active)
                        .on_hover_text(tip)
                        .clicked()
                    {
                        settings.achievement_popups = mode;
                    }
                }

                ui.add_space(8.0);
                if parchment_button(ui, "Test Popup", vec2(96.0, 26.0), false)
                    .on_hover_text("Preview the top-right KIU parchment achievement slide-out toast.")
                    .clicked()
                {
                    actions.push(Action::TestAchievementPopup);
                }
            });
        });

    ui.add_space(10.0);

    // 2. Category Filter Pills
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
        for filter in AchievementFilter::ALL {
            let active = menus.achievements.filter == filter;
            let pill_w = match filter {
                AchievementFilter::All => 74.0,
                AchievementFilter::Story => 82.0,
                AchievementFilter::Intensity9 => 72.0,
                AchievementFilter::TreasureHunt => 132.0,
                AchievementFilter::Collection => 104.0,
                AchievementFilter::HighScores => 118.0,
            };
            if parchment_button(ui, filter.label_for(revealed), vec2(pill_w, 26.0), active).clicked() {
                menus.achievements.filter = filter;
            }
        }
    });

    ui.add_space(10.0);

    // 3. Content View: High Scores Table OR Achievement Cards
    if menus.achievements.filter == AchievementFilter::HighScores {
        tab_achievements_high_scores(ui, menus, revealed);
        return;
    }

    let filter = menus.achievements.filter;
    for def in CATALOG
        .iter()
        .filter(|d| (revealed || !d.is_post_ch9_spoiler()) && filter.matches(d))
    {
        let record = menus.achievements.store.unlocked_record(def.id);
        let unlocked = record.is_some();
        let ranked = record.is_none_or(|r| r.ranked);

        let (card_fill, card_stroke, card_shadow) = if unlocked {
            (
                IVORY_CARD,
                Stroke::new(1.5, INK),
                egui::Shadow {
                    offset: [0, 2],
                    blur: 0,
                    spread: 0,
                    color: PAPER_SHADOW,
                },
            )
        } else {
            (PAPER_LINE, Stroke::new(1.1, PAPER_SHADOW), egui::Shadow::NONE)
        };

        egui::Frame::new()
            .fill(card_fill)
            .stroke(card_stroke)
            .corner_radius(6)
            .inner_margin(Margin::symmetric(11, 8))
            .shadow(card_shadow)
            .show(ui, |ui| {
                ui.set_width(ui.available_width().max(220.0));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;

                    // Left character portrait stamp (or fallback storybook emblem) + points pill
                    let (med_rect, _) = ui.allocate_exact_size(vec2(56.0, 58.0), Sense::hover());
                    let center = pos2(med_rect.center().x, med_rect.min.y + 21.0);
                    paint_achievement_badge(
                        ui.ctx(),
                        ui.painter(),
                        center,
                        20.0,
                        def,
                        unlocked,
                        ranked,
                        1.0,
                        Some(&mut menus.achievements.icons),
                    );
                    let (pts_bg, pts_fg, pts_border) = if !unlocked {
                        (PAPER_SHADOW, INK, PAPER_SHADOW)
                    } else if ranked {
                        (RED, Color32::WHITE, INK)
                    } else {
                        (CASUAL_SLATE, Color32::WHITE, INK)
                    };
                    let pts_rect = Rect::from_center_size(
                        pos2(med_rect.center().x, med_rect.max.y - 7.5),
                        vec2(52.0, 15.5),
                    );
                    ui.painter().rect_filled(pts_rect, CornerRadius::same(7), pts_bg);
                    ui.painter().rect_stroke(
                        pts_rect,
                        CornerRadius::same(7),
                        Stroke::new(1.0, pts_border),
                        StrokeKind::Inside,
                    );
                    ui.painter().text(
                        pts_rect.center(),
                        Align2::CENTER_CENTER,
                        format!("{} PTS", def.points),
                        FontId::proportional(9.5),
                        pts_fg,
                    );

                    // Right details column
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - 4.0).max(140.0));
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 2.0);
                            ui.label(
                                RichText::new(def.display_title(revealed))
                                    .size(13.5)
                                    .strong()
                                    .color(if unlocked { INK } else { MUTED_INK }),
                            );
                            if def.is_win {
                                egui::Frame::new()
                                    .fill(RED)
                                    .stroke(Stroke::new(1.0, INK))
                                    .corner_radius(6)
                                    .inner_margin(Margin::symmetric(5, 1))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new("WIN")
                                                .size(9.5)
                                                .strong()
                                                .color(Color32::WHITE),
                                        );
                                    });
                            }
                            if let Some(rec) = record {
                                let (tag_bg, tag_fg, tag_label) = if rec.ranked {
                                    (ORANGE, INK, "RANKED")
                                } else {
                                    (CASUAL_SLATE, Color32::WHITE, "CASUAL")
                                };
                                egui::Frame::new()
                                    .fill(tag_bg)
                                    .stroke(Stroke::new(1.0, INK))
                                    .corner_radius(6)
                                    .inner_margin(Margin::symmetric(6, 1))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(tag_label)
                                                .size(9.5)
                                                .strong()
                                                .color(tag_fg),
                                        );
                                    });
                                ui.label(
                                    RichText::new(format_unix_date(rec.unlocked_at_unix))
                                        .size(10.5)
                                        .color(MUTED_INK),
                                );
                            }
                        });

                        ui.label(
                            RichText::new(def.description)
                                .size(12.0)
                                .color(MUTED_INK),
                        );

                        if !unlocked {
                            if let Some((cur, target, unit)) =
                                menus.achievements.store.progress_for(def)
                            {
                                ui.add_space(4.0);
                                let frac = if target > 0 {
                                    (cur.min(target) as f32) / (target as f32)
                                } else {
                                    0.0
                                };
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.set_width((ui.available_width() - 128.0).max(80.0));
                                        ui.add_space(3.0);
                                        paint_kiu_progress_bar(ui, frac, 7.5, ORANGE);
                                    });
                                    ui.label(
                                        RichText::new(format!(
                                            "{} / {} {unit}",
                                            format_commas(cur.min(target)),
                                            format_commas(target)
                                        ))
                                        .size(10.5)
                                        .strong()
                                        .color(MUTED_INK),
                                    );
                                });
                            }
                        }
                    });
                });
            });
        ui.add_space(5.0);
    }
}

#[cfg(not(target_os = "horizon"))]
fn tab_achievements_high_scores(ui: &mut Ui, menus: &Menus, post_ch9_revealed: bool) {
    use crate::achievements::format_commas;
    use crate::discord::KIU_CHAPTER_TITLES;
    use ach_palette::*;

    let progress = menus.achievements.store.progress();

    egui::Frame::new()
        .fill(IVORY_CARD)
        .stroke(Stroke::new(1.5, INK))
        .corner_radius(7)
        .inner_margin(Margin::symmetric(10, 8))
        .shadow(egui::Shadow {
            offset: [0, 2],
            blur: 0,
            spread: 0,
            color: PAPER_SHADOW,
        })
        .show(ui, |ui| {
            let total_w = ui.available_width().max(260.0);
            ui.set_width(total_w);
            let col_ch_end = 42.0_f32;
            let col_inten_w = 110.0_f32;
            let col_score_w = 116.0_f32;
            let col_score_x = total_w - col_inten_w - col_score_w;
            let col_inten_x = total_w - col_inten_w;

            // Header bar
            let (hdr_rect, _) = ui.allocate_exact_size(vec2(total_w, 26.0), Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(hdr_rect, CornerRadius::same(4), PAPER_LINE);
            painter.rect_stroke(
                hdr_rect,
                CornerRadius::same(4),
                Stroke::new(1.2, INK),
                StrokeKind::Inside,
            );
            let hdr_font = FontId::proportional(11.0);
            painter.text(
                pos2(hdr_rect.min.x + col_ch_end * 0.5, hdr_rect.center().y),
                Align2::CENTER_CENTER,
                "CH",
                hdr_font.clone(),
                INK,
            );
            painter.text(
                pos2(hdr_rect.min.x + col_ch_end + 8.0, hdr_rect.center().y),
                Align2::LEFT_CENTER,
                "CHAPTER",
                hdr_font.clone(),
                INK,
            );
            painter.text(
                pos2(hdr_rect.min.x + col_score_x + col_score_w - 10.0, hdr_rect.center().y),
                Align2::RIGHT_CENTER,
                "PERSONAL BEST",
                hdr_font.clone(),
                INK,
            );
            painter.text(
                pos2(hdr_rect.min.x + col_inten_x + col_inten_w * 0.5, hdr_rect.center().y),
                Align2::CENTER_CENTER,
                "MAX INTENSITY",
                hdr_font,
                INK,
            );

            ui.add_space(4.0);

            let visible_chapters = if post_ch9_revealed {
                KIU_CHAPTER_TITLES.len()
            } else {
                9
            };
            for (idx, title) in KIU_CHAPTER_TITLES.iter().take(visible_chapters).enumerate() {
                let score = progress.chapter_scores[idx];
                let inten = progress.chapter_intensities[idx];
                let (row_rect, _) = ui.allocate_exact_size(vec2(total_w, 26.0), Sense::hover());
                let painter = ui.painter();
                let row_bg = if idx % 2 == 0 { IVORY_CARD } else { PAPER };
                painter.rect_filled(row_rect, CornerRadius::same(3), row_bg);

                let cy = row_rect.center().y;
                // Chapter number
                painter.text(
                    pos2(row_rect.min.x + col_ch_end * 0.5, cy),
                    Align2::CENTER_CENTER,
                    format!("{:02}", idx + 1),
                    FontId::proportional(12.0),
                    RED,
                );
                // Chapter title (left-aligned, clipped safely before score column)
                let title_clip = Rect::from_min_max(
                    pos2(row_rect.min.x + col_ch_end + 8.0, row_rect.min.y),
                    pos2(row_rect.min.x + col_score_x - 8.0, row_rect.max.y),
                );
                painter.with_clip_rect(title_clip.intersect(painter.clip_rect())).text(
                    pos2(row_rect.min.x + col_ch_end + 8.0, cy),
                    Align2::LEFT_CENTER,
                    *title,
                    FontId::proportional(12.5),
                    INK,
                );
                // Personal best score (right-aligned)
                let score_str = if score > 0 {
                    format_commas(score as u64)
                } else {
                    "—".to_owned()
                };
                painter.text(
                    pos2(row_rect.min.x + col_score_x + col_score_w - 10.0, cy),
                    Align2::RIGHT_CENTER,
                    score_str,
                    FontId::proportional(12.5),
                    if score > 0 { INK } else { MUTED_INK },
                );
                // Max cleared intensity (centered badge/value)
                let inten_cx = row_rect.min.x + col_inten_x + col_inten_w * 0.5;
                if inten.is_finite() && inten >= 8.99 {
                    let pill = Rect::from_center_size(pos2(inten_cx, cy), vec2(56.0, 18.0));
                    painter.rect_filled(pill, CornerRadius::same(9), RED);
                    painter.rect_stroke(
                        pill,
                        CornerRadius::same(9),
                        Stroke::new(1.2, INK),
                        StrokeKind::Inside,
                    );
                    painter.text(
                        pill.center(),
                        Align2::CENTER_CENTER,
                        "★ 9.0",
                        FontId::proportional(11.0),
                        Color32::WHITE,
                    );
                } else if inten.is_finite() && inten > 0.0 {
                    painter.text(
                        pos2(inten_cx, cy),
                        Align2::CENTER_CENTER,
                        format!("{inten:.1}"),
                        FontId::proportional(12.5),
                        INK,
                    );
                } else {
                    painter.text(
                        pos2(inten_cx, cy),
                        Align2::CENTER_CENTER,
                        "—",
                        FontId::proportional(12.5),
                        MUTED_INK,
                    );
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The unified settings page on a screen this size, after it settles.
    fn shown(width: f32, height: f32) -> (egui::Rect, egui::Rect) {
        let ctx = egui::Context::default();
        let mut menus = Menus::default();
        menus.kiu_mode = true;
        menus.settings_open = true;
        let mut settings = Settings::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(width, height));
        for _ in 0..3 {
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            ctx.run_ui(input, |ui| {
                assert!(menus.options(ui.ctx(), &mut settings, None, &mut HudPreviewCache::default()).is_empty(), "nothing changed, nothing to do");
            })
            .drop_without_applying_deltas();
        }
        (ctx.memory(|memory| memory.area_rect(egui::Id::new("kiu options"))).unwrap(), screen)
    }

    #[test]
    fn the_options_fit_the_smallest_window_and_a_wide_one() {
        for (width, height) in [(400.0, 480.0), (1280.0, 720.0)] {
            let (window, screen) = shown(width, height);
            assert!(screen.contains_rect(window), "{window:?} in {screen:?}");
        }
    }

    #[test]
    fn the_options_open_tall_enough_to_read_on_a_big_window() {
        let (window, _) = shown(1920.0, 1080.0);
        assert!(window.height() > 300.0, "{window:?}");
    }

    #[test]
    fn parse_inline_md_handles_bold_italic_code_and_links() {
        let spans = parse_inline_md("Added **Undub** (`bcstm`), *smooth* [link](https://example.com)!");
        assert_eq!(
            spans,
            vec![
                MdSpan::Text("Added "),
                MdSpan::Bold("Undub"),
                MdSpan::Text(" ("),
                MdSpan::Code("bcstm"),
                MdSpan::Text("), "),
                MdSpan::Italic("smooth"),
                MdSpan::Text(" "),
                MdSpan::Link { label: "link", url: "https://example.com" },
                MdSpan::Text("!"),
            ]
        );
        // Unclosed delimiters fall back safely to literal text without panicking.
        assert_eq!(parse_inline_md("a * b ` c [d"), vec![
            MdSpan::Text("a "),
            MdSpan::Text("*"),
            MdSpan::Text(" b "),
            MdSpan::Text("`"),
            MdSpan::Text(" c "),
            MdSpan::Text("["),
            MdSpan::Text("d"),
        ]);
    }

    #[test]
    fn changelog_modal_renders_cleanly_within_viewport() {
        assert!(RAW_CHANGELOG_MD.contains("Wings & Voices"));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1280.0, 720.0));
        let ctx = egui::Context::default();
        let mut menus = Menus::default();
        menus.changelog_open = true;
        for _ in 0..2 {
            ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                menus.changelog_modal(ui.ctx());
            })
            .drop_without_applying_deltas();
        }
        let rect = ctx
            .memory(|m| m.area_rect(egui::Id::new("kiu changelog")))
            .expect("changelog modal should render");
        assert!(screen.contains_rect(rect), "changelog modal {rect:?} overflowed {screen:?}");
    }

    #[test]
    fn closed_options_show_nothing() {
        let ctx = egui::Context::default();
        let mut menus = Menus::default();
        let mut settings = Settings::default();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            menus.options(ui.ctx(), &mut settings, None, &mut HudPreviewCache::default());
        })
        .drop_without_applying_deltas();
        assert!(ctx.memory(|memory| memory.area_rect(egui::Id::new("kiu options"))).is_none());
    }

    #[test]
    fn all_settings_tabs_render_cleanly_within_viewport() {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1280.0, 720.0));
        for tab in SettingsTab::ALL {
            let ctx = egui::Context::default();
            let mut menus = Menus::default();
            menus.kiu_mode = true;
            menus.settings_open = true;
            menus.settings_tab = tab;
            let mut settings = Settings::default();
            for _ in 0..3 {
                let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                ctx.run_ui(input, |ui| {
                    assert!(menus.options(ui.ctx(), &mut settings, None, &mut HudPreviewCache::default()).is_empty());
                })
                .drop_without_applying_deltas();
            }
            let rect = ctx.memory(|m| m.area_rect(egui::Id::new("kiu options"))).unwrap();
            assert!(screen.contains_rect(rect), "tab {tab:?}: {rect:?} not in {screen:?}");
        }
    }

    #[test]
    fn page_navigation_animates_smoothly_between_setup_and_settings() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1280.0, 720.0));
        let mut menus = Menus::default();
        menus.kiu_mode = true;
        let mut settings = Settings::default();

        // Frame 0: settled on setup page (anim == 0.0).
        ctx.run_ui(egui::RawInput { screen_rect: Some(screen), time: Some(0.0), ..Default::default() }, |ui| {
            menus.kiu_setup(ui, &crate::menus::KiuSetupStage::NeedsRom { notice: None, hovered_file: false });
            menus.options(ui.ctx(), &mut settings, None, &mut HudPreviewCache::default());
        })
        .drop_without_applying_deltas();
        assert_eq!(menus.settings_anim, 0.0);

        // User opens Settings -> advance through midpoint and settle.
        menus.settings_open = true;
        let mut saw_mid = false;
        for step in 1..=20 {
            let t = step as f64 * 0.025;
            ctx.run_ui(egui::RawInput { screen_rect: Some(screen), time: Some(t), ..Default::default() }, |ui| {
                menus.kiu_setup(ui, &crate::menus::KiuSetupStage::NeedsRom { notice: None, hovered_file: false });
                menus.options(ui.ctx(), &mut settings, None, &mut HudPreviewCache::default());
            })
            .drop_without_applying_deltas();
            if menus.settings_anim > 0.1 && menus.settings_anim < 0.9 {
                saw_mid = true;
            }
        }
        assert!(saw_mid, "expected smooth intermediate animation frames");
        assert!((menus.settings_anim - 1.0).abs() < 1e-4, "expected settled at 1.0, got {}", menus.settings_anim);

        // User navigates back -> animates smoothly back to 0.0.
        menus.settings_open = false;
        let mut saw_back_mid = false;
        for step in 21..=45 {
            let t = step as f64 * 0.025;
            ctx.run_ui(egui::RawInput { screen_rect: Some(screen), time: Some(t), ..Default::default() }, |ui| {
                menus.kiu_setup(ui, &crate::menus::KiuSetupStage::NeedsRom { notice: None, hovered_file: false });
                menus.options(ui.ctx(), &mut settings, None, &mut HudPreviewCache::default());
            })
            .drop_without_applying_deltas();
            if menus.settings_anim > 0.1 && menus.settings_anim < 0.9 {
                saw_back_mid = true;
            }
        }
        assert!(saw_back_mid, "expected smooth reverse animation frames");
        assert!(menus.settings_anim.abs() < 1e-4, "expected settled at 0.0, got {}", menus.settings_anim);
    }

    #[test]
    fn storage_ui_states_render_cleanly_on_setup_and_system_tab() {
        use crate::storage::{MigrationProgressView, StorageMode};
        use egui::{Pos2, Rect};
        use std::path::PathBuf;

        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));
        let mut settings = Settings::default();
        settings.rom_path = Some(PathBuf::from("/home/player/.local/share/zakuro/game/kiu.3ds"));

        // 1. First-run setup screen (Standard & Portable + error banner)
        let mut menus = Menus::default();
        menus.kiu_mode = true;
        menus.storage.mode = StorageMode::Portable;
        menus.storage.data_dir = Some(PathBuf::from("/home/player/Games/UprisingRecompiled/portable"));
        menus.storage.first_run_error = Some("Cannot write to C:\\Program Files\\UprisingRecompiled".to_owned());
        ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            let _ = menus.kiu_setup(ui, &crate::menus::KiuSetupStage::NeedsRom { notice: None, hovered_file: false });
        })
        .drop_without_applying_deltas();

        // 2. Settings -> System tab across all STORAGE states
        menus.settings_open = true;
        menus.settings_anim = 1.0;
        menus.settings_tab = SettingsTab::System;
        menus.storage.first_run_error = None;
        menus.storage.standard_data_dir = Some(PathBuf::from("/home/player/.local/share/zakuro"));
        menus.storage.portable_dir = Some(PathBuf::from("/home/player/Games/UprisingRecompiled/portable"));

        // 2a. Standard with expanded switch confirmation panel
        menus.storage.mode = StorageMode::Standard;
        menus.storage.data_dir = menus.storage.standard_data_dir.clone();
        menus.storage.switch_panel_open = true;
        menus.storage.copy_existing = true;
        menus.storage.cleanup_old = true;
        menus.storage.old_folder_size = Some(1_986_422_374);
        ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            let _ = menus.options(ui.ctx(), &mut settings, None, &mut HudPreviewCache::default());
        })
        .drop_without_applying_deltas();

        // 2b. Active migration progress bar
        menus.storage.migration_progress = Some(MigrationProgressView {
            phase_label: "Copying files... 640.0 MB / 1.85 GB".to_owned(),
            copied_bytes: 671_088_640,
            total_bytes: 1_986_422_374,
        });
        ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            let _ = menus.options(ui.ctx(), &mut settings, None, &mut HudPreviewCache::default());
        })
        .drop_without_applying_deltas();

        // 2c. Portable mode with standalone leftover AppData cleanup (collapsed & 2-step confirm)
        menus.storage.migration_progress = None;
        menus.storage.switch_panel_open = false;
        menus.storage.mode = StorageMode::Portable;
        menus.storage.data_dir = menus.storage.portable_dir.clone();
        menus.storage.leftover_standard_size = Some(1_986_422_374);
        for confirm in [false, true] {
            menus.storage.confirm_leftover_cleanup = confirm;
            ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                let _ = menus.options(ui.ctx(), &mut settings, None, &mut HudPreviewCache::default());
            })
            .drop_without_applying_deltas();
        }
    }

    /// Headless 1280x720 PNG rasterizer for visually inspecting the Portable / Local mode UI
    /// on both the first-run KIU setup screen (`KIU_PORTABLE_FIRST_RUN_OUT`) and Settings -> System
    /// with the STORAGE confirmation panel expanded (`KIU_PORTABLE_SYSTEM_OUT`).
    #[test]
    #[ignore = "set KIU_PORTABLE_FIRST_RUN_OUT and KIU_PORTABLE_SYSTEM_OUT to render previews"]
    fn render_portable_mode_ui_previews() {
        use crate::storage::StorageMode;
        use egui::{Pos2, Rect};
        use std::collections::HashMap;
        use std::path::{Path, PathBuf};

        let first_run_out = PathBuf::from(
            std::env::var("KIU_PORTABLE_FIRST_RUN_OUT")
                .expect("set KIU_PORTABLE_FIRST_RUN_OUT to output PNG path"),
        );
        let system_out = PathBuf::from(
            std::env::var("KIU_PORTABLE_SYSTEM_OUT")
                .expect("set KIU_PORTABLE_SYSTEM_OUT to output PNG path"),
        );

        let rasterize = |save_to: &Path, mut draw: Box<dyn FnMut(&mut egui::Ui)>| {
            const W: u32 = 1280;
            const H: u32 = 720;
            let ctx = egui::Context::default();
            for candidate in [
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            ] {
                if let Ok(bytes) = std::fs::read(candidate) {
                    let mut fonts = egui::FontDefinitions::default();
                    fonts
                        .font_data
                        .insert("sys_fallback".to_owned(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
                    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                        fonts.families.entry(family).or_default().push("sys_fallback".to_owned());
                    }
                    ctx.set_fonts(fonts);
                    break;
                }
            }

            let mut textures: HashMap<egui::TextureId, (u32, u32, Vec<[u8; 4]>)> = HashMap::new();
            let mut final_primitives = Vec::new();
            for frame in 0..6 {
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(W as f32, H as f32))),
                        time: Some(frame as f64 * 0.15),
                        ..Default::default()
                    },
                    |ui| draw(ui),
                );
                for (id, deltas) in std::mem::take(&mut out.textures_delta.set) {
                    for delta in deltas {
                        let egui::ImageData::Color(img) = delta.image;
                        let (tw, th) = (img.width() as u32, img.height() as u32);
                        if let Some([ox, oy]) = delta.pos {
                            if let Some((ew, _eh, pix)) = textures.get_mut(&id) {
                                for y in 0..th {
                                    for x in 0..tw {
                                        let dst = ((oy as u32 + y) * *ew + (ox as u32 + x)) as usize;
                                        if dst < pix.len() {
                                            pix[dst] = img.pixels[(y * tw + x) as usize].to_array();
                                        }
                                    }
                                }
                            }
                        } else {
                            let pix = img.pixels.iter().map(|c| c.to_array()).collect();
                            textures.insert(id, (tw, th, pix));
                        }
                    }
                }
                let _ = std::mem::take(&mut out.textures_delta.free);
                if frame == 5 {
                    final_primitives = ctx.tessellate(std::mem::take(&mut out.shapes), 1.0);
                }
            }

            let mut fb = vec![[18u8, 16, 22, 255]; (W * H) as usize];
            let sample_tex = |id: egui::TextureId, u: f32, v: f32| -> [f32; 4] {
                let Some((tw, th, pix)) = textures.get(&id) else {
                    return [1.0, 1.0, 1.0, 1.0];
                };
                let fx = (u.clamp(0.0, 1.0) * (*tw as f32) - 0.5).clamp(0.0, (*tw - 1) as f32);
                let fy = (v.clamp(0.0, 1.0) * (*th as f32) - 0.5).clamp(0.0, (*th - 1) as f32);
                let x0 = fx.floor() as u32;
                let y0 = fy.floor() as u32;
                let x1 = (x0 + 1).min(*tw - 1);
                let y1 = (y0 + 1).min(*th - 1);
                let tx = fx - x0 as f32;
                let ty = fy - y0 as f32;
                let p00 = pix[(y0 * *tw + x0) as usize];
                let p10 = pix[(y0 * *tw + x1) as usize];
                let p01 = pix[(y1 * *tw + x0) as usize];
                let p11 = pix[(y1 * *tw + x1) as usize];
                let mut out = [0.0f32; 4];
                for c in 0..4 {
                    let top = p00[c] as f32 * (1.0 - tx) + p10[c] as f32 * tx;
                    let bot = p01[c] as f32 * (1.0 - tx) + p11[c] as f32 * tx;
                    out[c] = (top * (1.0 - ty) + bot * ty) / 255.0;
                }
                out
            };

            for clipped in final_primitives {
                let egui::epaint::Primitive::Mesh(mesh) = clipped.primitive else {
                    continue;
                };
                let cx0 = (clipped.clip_rect.min.x.floor() as i32).clamp(0, W as i32);
                let cy0 = (clipped.clip_rect.min.y.floor() as i32).clamp(0, H as i32);
                let cx1 = (clipped.clip_rect.max.x.ceil() as i32).clamp(0, W as i32);
                let cy1 = (clipped.clip_rect.max.y.ceil() as i32).clamp(0, H as i32);
                for tri in mesh.indices.chunks_exact(3) {
                    let v0 = mesh.vertices[tri[0] as usize];
                    let v1 = mesh.vertices[tri[1] as usize];
                    let v2 = mesh.vertices[tri[2] as usize];
                    let min_x = v0.pos.x.min(v1.pos.x).min(v2.pos.x).floor() as i32;
                    let max_x = v0.pos.x.max(v1.pos.x).max(v2.pos.x).ceil() as i32;
                    let min_y = v0.pos.y.min(v1.pos.y).min(v2.pos.y).floor() as i32;
                    let max_y = v0.pos.y.max(v1.pos.y).max(v2.pos.y).ceil() as i32;
                    let bx0 = min_x.max(cx0);
                    let bx1 = max_x.min(cx1 - 1);
                    let by0 = min_y.max(cy0);
                    let by1 = max_y.min(cy1 - 1);
                    if bx0 > bx1 || by0 > by1 {
                        continue;
                    }
                    let area = (v1.pos.x - v0.pos.x) * (v2.pos.y - v0.pos.y)
                        - (v2.pos.x - v0.pos.x) * (v1.pos.y - v0.pos.y);
                    if area.abs() < 1e-5 {
                        continue;
                    }
                    let inv_area = 1.0 / area;
                    let c0 = v0.color.to_array();
                    let c1 = v1.color.to_array();
                    let c2 = v2.color.to_array();
                    for py in by0..=by1 {
                        let y = py as f32 + 0.5;
                        for px in bx0..=bx1 {
                            let x = px as f32 + 0.5;
                            let w0 = ((v1.pos.x - x) * (v2.pos.y - y) - (v2.pos.x - x) * (v1.pos.y - y)) * inv_area;
                            let w1 = ((v2.pos.x - x) * (v0.pos.y - y) - (v0.pos.x - x) * (v2.pos.y - y)) * inv_area;
                            let w2 = 1.0 - w0 - w1;
                            if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                                continue;
                            }
                            let u = w0 * v0.uv.x + w1 * v1.uv.x + w2 * v2.uv.x;
                            let v = w0 * v0.uv.y + w1 * v1.uv.y + w2 * v2.uv.y;
                            let tex = sample_tex(mesh.texture_id, u, v);
                            let mut sr = [0.0f32; 4];
                            for i in 0..4 {
                                let vc = (w0 * c0[i] as f32 + w1 * c1[i] as f32 + w2 * c2[i] as f32) / 255.0;
                                sr[i] = vc * tex[i];
                            }
                            let dst = &mut fb[(py as u32 * W + px as u32) as usize];
                            let inv_a = (1.0 - sr[3]).clamp(0.0, 1.0);
                            dst[0] = ((sr[0] + (dst[0] as f32 / 255.0) * inv_a) * 255.0).round().clamp(0.0, 255.0) as u8;
                            dst[1] = ((sr[1] + (dst[1] as f32 / 255.0) * inv_a) * 255.0).round().clamp(0.0, 255.0) as u8;
                            dst[2] = ((sr[2] + (dst[2] as f32 / 255.0) * inv_a) * 255.0).round().clamp(0.0, 255.0) as u8;
                            dst[3] = 255;
                        }
                    }
                }
            }

            if let Some(parent) = save_to.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let raw: Vec<u8> = fb.into_iter().flat_map(|p| p).collect();
            let img = image::RgbaImage::from_raw(W, H, raw).expect("valid 1280x720 buffer");
            img.save(save_to).expect("saved preview PNG");
        };

        // Scene 1: First-run KIU Setup screen showing Portable / Local mode checkbox
        {
            let mut menus = Menus::default();
            menus.kiu_mode = true;
            menus.storage.mode = StorageMode::Portable;
            menus.storage.data_dir = Some(PathBuf::from("C:\\Games\\UprisingRecompiled\\portable"));
            menus.storage.portable_dir = menus.storage.data_dir.clone();
            menus.storage.standard_data_dir = Some(PathBuf::from("C:\\Users\\Pit\\AppData\\Roaming\\zakuro"));
            rasterize(
                &first_run_out,
                Box::new(move |ui| {
                    let _ = menus.kiu_setup(
                        ui,
                        &crate::menus::KiuSetupStage::NeedsRom {
                            notice: None,
                            hovered_file: false,
                        },
                    );
                }),
            );
        }

        // Scene 2: Settings -> System tab with STORAGE section & expanded migration / cleanup panel
        {
            let mut menus = Menus::default();
            menus.kiu_mode = true;
            menus.settings_open = true;
            menus.settings_anim = 1.0;
            menus.settings_tab = SettingsTab::System;
            menus.storage.mode = StorageMode::Standard;
            menus.storage.data_dir = Some(PathBuf::from("C:\\Users\\Pit\\AppData\\Roaming\\zakuro"));
            menus.storage.settings_path = Some(PathBuf::from("C:\\Users\\Pit\\AppData\\Roaming\\zakuro\\settings.toml"));
            menus.storage.standard_data_dir = menus.storage.data_dir.clone();
            menus.storage.portable_dir = Some(PathBuf::from("D:\\Games\\UprisingRecompiled\\portable"));
            menus.storage.switch_panel_open = true;
            menus.storage.copy_existing = true;
            menus.storage.cleanup_old = true;
            menus.storage.old_folder_size = Some(1_986_422_374);
            let mut settings = Settings::default();
            settings.rom_path = Some(PathBuf::from("/home/pit/.local/share/zakuro/game/kiu.3ds"));
                rasterize(
                &system_out,
                Box::new(move |ui| {
                    let _ = menus.options(ui.ctx(), &mut settings, None, &mut HudPreviewCache::default());
                }),
            );
        }
    }

    #[test]
    fn expanded_hud_editor_renders_nudges_and_closes_cleanly() {
        let mut hud_preview = HudPreviewCache::default();
        // Populate a mix of real captured assets (leaving others on stylized vector fallback).
        for kind in [
            PreviewAssetKind::Backdrop,
            PreviewAssetKind::Counters,
            PreviewAssetKind::Powers,
            PreviewAssetKind::PortraitLeft,
        ] {
            hud_preview.ingest_rgba(kind, 8, 4, vec![180u8; 8 * 4 * 4], None);
        }

        for (w, h) in [
            (400.0, 480.0),
            (960.0, 540.0),
            (1200.0, 540.0),
            (1280.0, 720.0),
            (1280.0, 800.0),
            (1920.0, 1080.0),
            (2560.0, 1440.0),
        ] {
            let ctx = egui::Context::default();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(w, h));
            let mut menus = Menus::default();
            menus.kiu_mode = true;
            menus.settings_open = true;
            menus.settings_tab = SettingsTab::Hud;
            menus.hud_editor_open = true;
            let mut settings = Settings::default();
            // Hide one fixed and one movable widget to exercise dashed ghost outlines.
            settings.hud.show_score = false;
            settings.hud.show_buffs = false;

            for _ in 0..3 {
                let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                ctx.run_ui(input, |ui| {
                    assert!(menus.options(ui.ctx(), &mut settings, None, &mut hud_preview).is_empty());
                })
                .drop_without_applying_deltas();
            }
            let editor_rect = ctx
                .memory(|m| m.area_rect(egui::Id::new("kiu_hud_editor")))
                .expect("expanded HUD editor parchment card exists");
            assert!(screen.contains_rect(editor_rect), "editor ({w}x{h}): {editor_rect:?} not in {screen:?}");
            if w >= 1200.0 && h <= 560.0 {
                let canvas_rect = ctx
                    .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("kiu_hud_editor_canvas_rect")))
                    .expect("canvas rect recorded");
                assert!(
                    canvas_rect.width() >= 600.0 && canvas_rect.height() >= 340.0,
                    "landscape mobile HUD canvas should fill a generous chunk of the card ({w}x{h}): {canvas_rect:?}"
                );
            }
            assert!(
                ctx.memory(|m| m.area_rect(egui::Id::new("kiu options"))).is_none(),
                "underlying Settings card should not render while HUD Layout Designer is open ({w}x{h})"
            );

            // ArrowRight nudges the default-selected Counters widget -> Custom anchor + Action::Settings.
            let mut nudge_input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            nudge_input.events.push(egui::Event::Key {
                key: egui::Key::ArrowRight,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            });
            let mut actions = Vec::new();
            ctx.run_ui(nudge_input, |ui| {
                actions = menus.options(ui.ctx(), &mut settings, None, &mut hud_preview);
            })
            .drop_without_applying_deltas();
            assert_eq!(settings.hud.counters_anchor, HudCorner::Custom);
            assert_eq!(settings.hud.preset, HudPreset::Custom);
            assert!(actions.contains(&Action::Settings), "expected live settings sync on nudge");

            // Escape closes ONLY the expanded HUD editor overlay, leaving settings open.
            let mut esc_input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            esc_input.events.push(egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            });
            ctx.run_ui(esc_input, |ui| {
                let _ = menus.options(ui.ctx(), &mut settings, None, &mut hud_preview);
            })
            .drop_without_applying_deltas();
            assert!(!menus.hud_editor_open, "Esc should close expanded HUD editor");
            assert!(menus.settings_open, "Esc in expanded HUD editor should keep Settings open");
        }

        // Verify snap & clamp math honors flush [0..400] x [0..240] and zero-margin edge snapping.
        let canvas = egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 540.0));
        let (snapped, gx, gy) = snap_and_clamp_island([2.5, 2.0], [70.0, 29.0], canvas, true);
        assert_eq!(snapped, [0.0, 0.0]);
        assert_eq!(gx, Some(0.0));
        assert_eq!(gy, Some(0.0));

        let (clamped, _, _) = snap_and_clamp_island([999.0, -50.0], [122.0, 42.5], canvas, false);
        assert_eq!(clamped, [400.0 - 122.0, 0.0]);
    }

    #[test]
    fn photoshop_corner_resize_and_air_ground_editor_modes() {
        // 1. Movable island (Counters): dragging SE corner keeps NW anchored and scales proportionally.
        let start = [200.0_f32, 40.0, 70.0, 30.0];
        let (scale_se, pos_se) = compute_corner_resize(
            EditorWidget::Counters,
            ResizeCorner::SE,
            false,
            start,
            1.0,
            [200.0 + 70.0 * 1.30, 40.0 + 30.0 * 1.30],
        );
        assert!((scale_se - 1.30).abs() < 1e-3, "SE drag scale={scale_se}");
        let pos_se = pos_se.expect("movable widget returns updated pos");
        assert!((pos_se[0] - 200.0).abs() < 1e-3 && (pos_se[1] - 40.0).abs() < 1e-3, "NW must stay fixed: {pos_se:?}");

        // Dragging NW corner keeps SE anchored (270, 70) and shifts top-left cleanly.
        let (scale_nw, pos_nw) = compute_corner_resize(
            EditorWidget::Counters,
            ResizeCorner::NW,
            false,
            start,
            1.0,
            [270.0 - 70.0 * 1.20, 70.0 - 30.0 * 1.20],
        );
        assert!((scale_nw - 1.20).abs() < 1e-3, "NW drag scale={scale_nw}");
        let pos_nw = pos_nw.expect("movable widget returns updated pos");
        assert!((pos_nw[0] - (270.0 - 70.0 * 1.20)).abs() < 1e-2);
        assert!((pos_nw[1] - (70.0 - 30.0 * 1.20)).abs() < 1e-2);

        // 2. Fixed corner widgets: Health scales around NW, Score around NE, Portraits around bottom corners.
        let (hp_scale, hp_pos) = compute_corner_resize(
            EditorWidget::Health,
            ResizeCorner::SE,
            false,
            [2.0, 3.0, 148.0, 30.5],
            1.0,
            [2.0 + 148.0 * 1.40, 3.0 + 30.5 * 1.40],
        );
        assert!((hp_scale - 1.40).abs() < 1e-3 && hp_pos.is_none());

        let (score_scale, score_pos) = compute_corner_resize(
            EditorWidget::Score,
            ResizeCorner::SW,
            false,
            [306.0, 0.0, 94.0, 35.0],
            1.0,
            [400.0 - 94.0 * 0.70, 35.0 * 0.70],
        );
        assert!((score_scale - 0.70).abs() < 1e-3 && score_pos.is_none());

        let (p_scale, p_pos) = compute_corner_resize(
            EditorWidget::Portraits,
            ResizeCorner::NW,
            true,
            [336.0, 162.0, 64.0, 78.0],
            1.0,
            [400.0 - 64.0 * 1.25, 240.0 - 78.0 * 1.25],
        );
        assert!((p_scale - 1.25).abs() < 1e-3 && p_pos.is_none());

        // 3. Keyboard resize shortcuts (+/- adjust selected element scale by 5%, R resets scale & pos)
        //    and independent Air vs. Ground editing in the HUD Layout Designer.
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));
        let mut settings = Settings::default();
        let mut menus = Menus::default();
        menus.kiu_mode = true;
        menus.settings_open = true;
        menus.settings_anim = 1.0;
        menus.settings_tab = SettingsTab::Hud;
        menus.hud_editor_open = true;
        menus.hud_combat_mode = HudCombatMode::Air;
        let mut hud_preview = HudPreviewCache::default();

        // Warmup frame in Air mode (default selected = Counters).
        ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            let _ = menus.options(ui.ctx(), &mut settings, None, &mut hud_preview);
        })
        .drop_without_applying_deltas();

        // Press '+' to enlarge Air Counters by +5% without touching Ground Counters!
        let mut plus_input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        plus_input.events.push(egui::Event::Key {
            key: egui::Key::Plus,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        ctx.run_ui(plus_input, |ui| {
            let _ = menus.options(ui.ctx(), &mut settings, None, &mut hud_preview);
        })
        .drop_without_applying_deltas();
        assert!((settings.hud.air.counters_scale - 1.05).abs() < 1e-4, "Air counters scale={}", settings.hud.air.counters_scale);
        assert!((settings.hud.counters_scale - 1.0).abs() < 1e-4, "Ground counters scale must stay untouched");
        assert!(menus.hud_replace_prompt.is_none(), "no saved Custom HUD: nothing to ask");
        assert_eq!(settings.hud.air.preset, HudPreset::Custom);
        assert_eq!(settings.hud.preset, HudPreset::Full);

        // Press 'R' to reset Air Counters scale back to 1.0.
        let mut reset_input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        reset_input.events.push(egui::Event::Key {
            key: egui::Key::R,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        ctx.run_ui(reset_input, |ui| {
            let _ = menus.options(ui.ctx(), &mut settings, None, &mut hud_preview);
        })
        .drop_without_applying_deltas();
        assert!((settings.hud.air.counters_scale - 1.0).abs() < 1e-4);
        assert_eq!(settings.hud.air.preset, HudPreset::Full);
        // the Custom layout made with '+' is kept, for choosing Custom again
        let saved = settings.hud.air.custom_layout.expect("Air Custom layout saved by the edit");
        assert!((saved.counters_scale - 1.05).abs() < 1e-4);
        assert_eq!(settings.hud.custom_layout, None);

        // Also render Air mode in tab_hud (non-modal) cleanly.
        menus.hud_editor_open = false;
        ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            let _ = menus.options(ui.ctx(), &mut settings, None, &mut hud_preview);
        })
        .drop_without_applying_deltas();
    }

    fn key_event(key: egui::Key) -> egui::Event {
        egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    /// One settings frame with `keys` pressed; returns the frame's actions and output events.
    fn settings_frame(
        ctx: &egui::Context,
        menus: &mut Menus,
        settings: &mut Settings,
        hud_preview: &mut HudPreviewCache,
        keys: &[egui::Key],
    ) -> (Vec<Action>, Vec<egui::output::OutputEvent>) {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));
        let mut input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        input.events.extend(keys.iter().map(|&key| key_event(key)));
        let mut actions = Vec::new();
        let mut output = ctx.run_ui(input, |ui| {
            actions = menus.options(ui.ctx(), settings, None, hud_preview);
        });
        let events = std::mem::take(&mut output.platform_output.events);
        output.drop_without_applying_deltas();
        (actions, events)
    }

    #[test]
    fn hud_editor_asks_before_an_edit_on_a_preset_replaces_the_custom_hud() {
        let ctx = egui::Context::default();
        let mut settings = Settings::default();
        // a saved Air Custom HUD (score hidden), then the Full preset
        settings.hud.air.show_score = false;
        settings.hud.air.sync_preset();
        settings.hud.air.apply_preset(HudPreset::Full);
        let saved = settings.hud.air.custom_layout.expect("saved Custom HUD");
        let mut menus = Menus::default();
        menus.kiu_mode = true;
        menus.settings_open = true;
        menus.settings_anim = 1.0;
        menus.settings_tab = SettingsTab::Hud;
        menus.hud_editor_open = true;
        menus.hud_combat_mode = HudCombatMode::Air;
        let mut hud_preview = HudPreviewCache::default();
        let mut frame = |menus: &mut Menus, settings: &mut Settings, keys: &[egui::Key]| {
            settings_frame(&ctx, menus, settings, &mut hud_preview, keys).0
        };
        frame(&mut menus, &mut settings, &[]);
        let full = settings.hud.clone();

        // '+' on Full would replace the saved Custom HUD: held, and asked about
        let actions = frame(&mut menus, &mut settings, &[egui::Key::Plus]);
        assert!(menus.hud_replace_prompt.is_some());
        assert_eq!(settings.hud, full, "the edit waits for an answer");
        assert!(!actions.contains(&Action::Settings));
        // nothing below changes the HUD or editor selection while it is open
        let selected_before = ctx
            .data(|d| d.get_temp::<HudEditorState>(egui::Id::new("kiu_hud_editor_state")))
            .and_then(|s| s.selected);
        frame(&mut menus, &mut settings, &[egui::Key::Tab, egui::Key::H, egui::Key::R, egui::Key::Plus]);
        let selected_after = ctx
            .data(|d| d.get_temp::<HudEditorState>(egui::Id::new("kiu_hud_editor_state")))
            .and_then(|s| s.selected);
        assert_eq!(selected_after, selected_before, "HUD Layout Designer shortcuts must not fire behind modal");
        assert_eq!(settings.hud, full);
        // Tab moved modal focus from Cancel (0) to Replace (1); ArrowLeft returns to Cancel (0)
        frame(&mut menus, &mut settings, &[egui::Key::ArrowLeft]);
        // focus is back on Cancel: Enter (A) changes nothing
        let cancel_id = ctx.memory(|m| m.focused());
        frame(&mut menus, &mut settings, &[egui::Key::Enter]);
        assert!(menus.hud_replace_prompt.is_none());
        assert_ne!(ctx.memory(|m| m.focused()), cancel_id, "closing modal must not leave stale focus on Cancel");
        assert_eq!(settings.hud, full);

        // Esc (B) cancels too, and leaves the HUD Layout editor open
        frame(&mut menus, &mut settings, &[egui::Key::Plus]);
        assert!(menus.hud_replace_prompt.is_some());
        frame(&mut menus, &mut settings, &[egui::Key::Escape]);
        assert!(menus.hud_replace_prompt.is_none());
        assert!(menus.hud_editor_open && menus.settings_open);
        assert_eq!(settings.hud, full);
        assert_eq!(settings.hud.air.custom_layout, Some(saved));

        // Replace Custom applies the edit, switches to Custom and saves it as the Custom HUD
        frame(&mut menus, &mut settings, &[egui::Key::Plus]);
        frame(&mut menus, &mut settings, &[egui::Key::ArrowRight]);
        let actions = frame(&mut menus, &mut settings, &[egui::Key::Enter]);
        assert!(menus.hud_replace_prompt.is_none());
        assert!(actions.contains(&Action::Settings));
        assert_eq!(settings.hud.air.preset, HudPreset::Custom);
        assert!((settings.hud.air.counters_scale - 1.05).abs() < 1e-4);
        let replaced = settings.hud.air.custom_layout.expect("saved");
        assert!(replaced.show_score && (replaced.counters_scale - 1.05).abs() < 1e-4);
        assert_eq!(settings.hud.custom_layout, None, "the Ground profile is not touched");

        // on Custom, further edits are not asked about
        frame(&mut menus, &mut settings, &[egui::Key::Plus]);
        assert!(menus.hud_replace_prompt.is_none());
        assert!((settings.hud.air.counters_scale - 1.10).abs() < 1e-4);
        let custom = settings.hud.air.clone();

        // back on a preset it asks again; "Edit my Custom HUD instead" drops the edit and
        // goes to the saved Custom HUD
        settings.hud.air.apply_preset(HudPreset::Minimal);
        frame(&mut menus, &mut settings, &[egui::Key::Plus]);
        assert!(menus.hud_replace_prompt.is_some());
        frame(&mut menus, &mut settings, &[egui::Key::ArrowDown]);
        frame(&mut menus, &mut settings, &[egui::Key::Enter]);
        assert!(menus.hud_replace_prompt.is_none());
        assert_eq!(settings.hud.air, custom);

        // closing the settings drops a held edit
        settings.hud.air.apply_preset(HudPreset::Clean);
        frame(&mut menus, &mut settings, &[egui::Key::Plus]);
        assert!(menus.hud_replace_prompt.is_some());
        menus.settings_open = false;
        frame(&mut menus, &mut settings, &[]);
        assert!(menus.hud_replace_prompt.is_none());
        assert_eq!(settings.hud.air.preset, HudPreset::Clean);
    }

    #[test]
    fn hud_tab_asks_before_an_edit_on_a_preset_replaces_the_custom_hud() {
        let ctx = egui::Context::default();
        let mut settings = Settings::default();
        // a saved Ground Custom HUD (health bar hidden), then the Full preset
        settings.hud.show_health = false;
        settings.hud.sync_preset();
        settings.hud.apply_preset(HudPreset::Full);
        let saved = settings.hud.custom_layout;
        let mut menus = Menus::default();
        menus.kiu_mode = true;
        menus.settings_open = true;
        menus.settings_anim = 1.0;
        menus.settings_tab = SettingsTab::Hud;
        let mut hud_preview = HudPreviewCache::default();
        let mut frame = |menus: &mut Menus, settings: &mut Settings, keys: &[egui::Key]| {
            settings_frame(&ctx, menus, settings, &mut hud_preview, keys).1
        };
        for _ in 0..3 {
            frame(&mut menus, &mut settings, &[]);
        }
        // Tab (as the keyboard and controller do) to the "Score" checkbox in the HUD tab rows
        let mut score = None;
        for _ in 0..120 {
            let events = frame(&mut menus, &mut settings, &[egui::Key::Tab]);
            let found = events.iter().any(|event| {
                matches!(event, egui::output::OutputEvent::FocusGained(info)
                    if info.typ == egui::WidgetType::Checkbox && info.label.as_deref() == Some("Score"))
            });
            if found {
                score = ctx.memory(|m| m.focused());
                break;
            }
        }
        let score = score.expect("Score checkbox reachable with Tab");
        let full = settings.hud.clone();

        // ticking it off on Full asks first
        frame(&mut menus, &mut settings, &[egui::Key::Space]);
        assert!(menus.hud_replace_prompt.is_some());
        assert_eq!(settings.hud, full);
        frame(&mut menus, &mut settings, &[egui::Key::Escape]);
        assert!(menus.hud_replace_prompt.is_none());
        assert!(menus.settings_open, "Esc answered the question, the settings stay open");
        assert_eq!(settings.hud, full);
        assert_eq!(settings.hud.custom_layout, saved);

        // asked again, and replaced
        ctx.memory_mut(|m| m.request_focus(score));
        frame(&mut menus, &mut settings, &[]);
        frame(&mut menus, &mut settings, &[egui::Key::Space]);
        assert!(menus.hud_replace_prompt.is_some());
        frame(&mut menus, &mut settings, &[egui::Key::ArrowRight]);
        frame(&mut menus, &mut settings, &[egui::Key::Enter]);
        assert!(menus.hud_replace_prompt.is_none());
        assert_eq!(settings.hud.preset, HudPreset::Custom);
        assert!(!settings.hud.show_score && settings.hud.show_health);
        let layout = settings.hud.custom_layout.expect("saved");
        assert!(!layout.show_score && layout.show_health);

        // with no saved Custom HUD, the same edit goes straight through
        let mut fresh = Settings::default();
        let mut fresh_menus = Menus::default();
        fresh_menus.kiu_mode = true;
        fresh_menus.settings_open = true;
        fresh_menus.settings_anim = 1.0;
        fresh_menus.settings_tab = SettingsTab::Hud;
        let ctx = egui::Context::default();
        let mut hud_preview = HudPreviewCache::default();
        for _ in 0..3 {
            settings_frame(&ctx, &mut fresh_menus, &mut fresh, &mut hud_preview, &[]);
        }
        let mut found = false;
        for _ in 0..120 {
            let (_, events) = settings_frame(&ctx, &mut fresh_menus, &mut fresh, &mut hud_preview, &[egui::Key::Tab]);
            if events.iter().any(|event| {
                matches!(event, egui::output::OutputEvent::FocusGained(info) if info.label.as_deref() == Some("Score"))
            }) {
                found = true;
                break;
            }
        }
        assert!(found);
        settings_frame(&ctx, &mut fresh_menus, &mut fresh, &mut hud_preview, &[egui::Key::Space]);
        assert!(fresh_menus.hud_replace_prompt.is_none());
        assert_eq!(fresh.hud.preset, HudPreset::Custom);
        assert!(!fresh.hud.show_score);
    }

    #[test]
    fn condensed_item_card_preview_layout_and_rendering() {
        let empty_tex = ResolvedHudTextures {
            is_rom_extracted: false,
            backdrop: None,
            health: None,
            score: None,
            counters: None,
            powers: None,
            air_orbs: None,
            buffs: None,
            item_card: None,
            portrait_left: None,
            portrait_right: None,
        };
        let full_hud = HudSettings::default();
        let full_layout = HudPreviewLayout::compute(&full_hud, HudCombatMode::Ground, &empty_tex);
        let expected_full_w = (zakuro_gpu::hud::ITEM_CARD_ISLAND.from[2] - zakuro_gpu::hud::ITEM_CARD_ISLAND.from[0])
            * zakuro_gpu::hud::ITEM_CARD_ISLAND.scale
            * PREVIEW_SCALE_X;
        assert!((full_layout.item_card[2] - expected_full_w).abs() < 0.2);
        // Verify default Buffs stack and default Full Item Card do not collide on the right edge.
        let buffs_bottom = full_layout.buffs[1] + full_layout.buffs[3];
        assert!(
            full_layout.item_card[1] >= buffs_bottom + 5.0,
            "default item card y={} should clear buffs bottom={buffs_bottom}",
            full_layout.item_card[1]
        );
        assert!(
            full_layout.item_card[1] + full_layout.item_card[3] <= full_layout.portrait_right[1] - 6.0,
            "default item card bottom should clear right portrait top={}",
            full_layout.portrait_right[1]
        );

        let mut condensed_hud = HudSettings::default();
        condensed_hud.item_card_condensed = true;
        let condensed_layout = HudPreviewLayout::compute(&condensed_hud, HudCombatMode::Ground, &empty_tex);
        let [cx, cy, cw, ch] = condensed_layout.item_card;
        let expected_cw = 72.0 * 0.44 * PREVIEW_SCALE_X;
        let expected_ch = 72.0 * 0.44;
        assert!((cw - expected_cw).abs() < 0.2 && (ch - expected_ch).abs() < 0.2, "compact size: {cw}x{ch}");
        let expected_cx = 400.0 - (400.0 - (360.0 + 72.0 * 0.44)) * PREVIEW_SCALE_X - cw;
        assert!((cx - expected_cx).abs() < 0.2 && (cy - 100.0).abs() < 0.2, "default right-edge dock: ({cx}, {cy})");
        assert!(cy >= buffs_bottom + 5.0, "condensed pickup should also clear buffs bottom={buffs_bottom}");

        // Custom drag position clamps flush to right edge (400 - cw) with zero wasted padding.
        condensed_hud.item_card_anchor = HudCorner::Custom;
        condensed_hud.item_card_pos = [380.0, 90.0];
        let custom_layout = HudPreviewLayout::compute(&condensed_hud, HudCombatMode::Ground, &empty_tex);
        assert!((custom_layout.item_card[0] - (400.0 - cw)).abs() < 0.2);
        assert!((custom_layout.item_card[1] - 90.0).abs() < 0.2);

        // Verify 1:1 parity between HudPreviewLayout::compute and zakuro_gpu::hud::resolve_island_for_config
        // across 50%, 100%, and 150% scales in BOTH Air Combat and Ground Combat!
        for mode in [HudCombatMode::Ground, HudCombatMode::Air] {
            for &scale in &[0.50_f32, 1.00, 1.50] {
                let mut h = HudSettings::default();
                h.counters_scale = scale;
                h.powers_scale = scale;
                h.buffs_scale = scale;
                h.item_card_scale = scale;
                h.air.counters_scale = scale;
                h.air.powers_scale = scale;
                h.air.item_card_scale = scale;
                let lay = HudPreviewLayout::compute(&h, mode, &empty_tex);
                let gcfg = h.to_gpu_config(mode);
                let (_, g_cnt) = zakuro_gpu::hud::resolve_island_for_config(
                    zakuro_gpu::hud::HudIslandKind::Counters,
                    &gcfg,
                    PREVIEW_SCALE_X,
                );
                let (_, g_pow) = zakuro_gpu::hud::resolve_island_for_config(
                    zakuro_gpu::hud::HudIslandKind::Powers,
                    &gcfg,
                    PREVIEW_SCALE_X,
                );
                let (_, g_itm) = zakuro_gpu::hud::resolve_island_for_config(
                    zakuro_gpu::hud::HudIslandKind::ItemCard,
                    &gcfg,
                    PREVIEW_SCALE_X,
                );
                assert_eq!(lay.counters, g_cnt);
                assert_eq!(lay.powers, g_pow);
                assert_eq!(lay.item_card, g_itm);
                assert!((lay.powers[1] - 36.0).abs() < 1e-4, "{mode:?} scale {scale}: powers y={}", lay.powers[1]);
                if mode == HudCombatMode::Ground {
                    let (_, g_buf) = zakuro_gpu::hud::resolve_island_for_config(
                        zakuro_gpu::hud::HudIslandKind::Buffs,
                        &gcfg,
                        PREVIEW_SCALE_X,
                    );
                    assert_eq!(lay.buffs, g_buf);
                }
            }
        }

        // Render both HUD tab and expanded editor with condensed pickups enabled cleanly.
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(1280.0, 720.0));
        let mut menus = Menus::default();
        menus.kiu_mode = true;
        menus.settings_open = true;
        menus.settings_tab = SettingsTab::Hud;
        menus.hud_editor_open = true;
        let mut settings = Settings { hud: condensed_hud, ..Settings::default() };
        let mut hud_preview = HudPreviewCache::default();
        for _ in 0..2 {
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            ctx.run_ui(input, |ui| {
                let _ = menus.options(ui.ctx(), &mut settings, None, &mut hud_preview);
            })
            .drop_without_applying_deltas();
        }
    }

    #[test]
    #[ignore = "requires local KIU_VERIFY_ROM and KIU_VERIFY_OUT paths"]
    fn render_official_rom_hud_editor_preview() {
        use std::collections::HashMap;
        use std::path::{Path, PathBuf};

        let rom_path = PathBuf::from(
            std::env::var("KIU_VERIFY_ROM").expect("set KIU_VERIFY_ROM to a local decrypted KIU ROM"),
        );
        let out_path = PathBuf::from(
            std::env::var("KIU_VERIFY_OUT").expect("set KIU_VERIFY_OUT to the output PNG path"),
        );
        let tab_out_path = std::env::var("KIU_VERIFY_TAB_OUT").ok().map(PathBuf::from);
        let air_out_path = std::env::var("KIU_VERIFY_AIR_OUT").ok().map(PathBuf::from);
        let air_tab_out_path = std::env::var("KIU_VERIFY_AIR_TAB_OUT").ok().map(PathBuf::from);
        let keep_dir = std::env::var("KIU_VERIFY_CACHE_DIR").ok().map(PathBuf::from);
        let cache_dir = keep_dir.clone().unwrap_or_else(|| {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            std::env::temp_dir().join(format!("zakuro_verify_hud_rom_{nanos}"))
        });
        let _ = std::fs::remove_dir_all(&cache_dir);

        let t0 = std::time::Instant::now();
        let count = crate::hud_rom_assets::ensure_official_hud_preview_assets(&rom_path, &cache_dir)
            .expect("ROM HUD extraction succeeded");
        let cold_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(count, PreviewAssetKind::COUNT);

        let t1 = std::time::Instant::now();
        let cached = crate::hud_rom_assets::ensure_official_hud_preview_assets(&rom_path, &cache_dir)
            .expect("cached stamp fast path succeeded");
        let warm_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(cached, PreviewAssetKind::COUNT);
        eprintln!("hud_rom_assets: cold={cold_ms:.1} ms, warm={warm_ms:.3} ms");

        let render_scene = |hud_editor_open: bool, combat_mode: HudCombatMode, save_to: &Path| {
            const W: u32 = 1280;
            const H: u32 = 720;
            let mut hud_preview = HudPreviewCache::load_from_cache_dir(&cache_dir);
            assert!(hud_preview.is_rom_extracted());
            assert_eq!(hud_preview.cached_count(), PreviewAssetKind::COUNT);
            assert_eq!(hud_preview.missing_mask(), 0);

            let ctx = egui::Context::default();
            // Load a system sans fallback font (matching live `gui.rs`) so Unicode arrows like `←` render cleanly.
            for candidate in [
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            ] {
                if let Ok(bytes) = std::fs::read(candidate) {
                    let mut fonts = egui::FontDefinitions::default();
                    fonts
                        .font_data
                        .insert("sys_fallback".to_owned(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
                    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                        fonts.families.entry(family).or_default().push("sys_fallback".to_owned());
                    }
                    ctx.set_fonts(fonts);
                    break;
                }
            }
            let mut settings = Settings::default();
            let mut menus = Menus::default();
            menus.kiu_mode = true;
            menus.settings_open = true;
            menus.settings_anim = 1.0;
            menus.settings_tab = SettingsTab::Hud;
            menus.hud_editor_open = hud_editor_open;
            menus.hud_combat_mode = combat_mode;

            let mut textures: HashMap<egui::TextureId, (u32, u32, Vec<[u8; 4]>)> = HashMap::new();
            let mut final_primitives = Vec::new();
            for frame in 0..6 {
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(W as f32, H as f32))),
                        time: Some(frame as f64 * 0.15),
                        ..Default::default()
                    },
                    |ui| {
                        let _ = menus.options(ui.ctx(), &mut settings, None, &mut hud_preview);
                    },
                );
                for (id, deltas) in std::mem::take(&mut out.textures_delta.set) {
                    for delta in deltas {
                        let egui::ImageData::Color(img) = delta.image;
                        let (tw, th) = (img.width() as u32, img.height() as u32);
                        if let Some([ox, oy]) = delta.pos {
                            if let Some((ew, _eh, pix)) = textures.get_mut(&id) {
                                for y in 0..th {
                                    for x in 0..tw {
                                        let dst = ((oy as u32 + y) * *ew + (ox as u32 + x)) as usize;
                                        if dst < pix.len() {
                                            pix[dst] = img.pixels[(y * tw + x) as usize].to_array();
                                        }
                                    }
                                }
                            }
                        } else {
                            let pix = img.pixels.iter().map(|c| c.to_array()).collect();
                            textures.insert(id, (tw, th, pix));
                        }
                    }
                }
                let _ = std::mem::take(&mut out.textures_delta.free);
                if frame == 5 {
                    final_primitives = ctx.tessellate(std::mem::take(&mut out.shapes), 1.0);
                }
            }

            // Software rasterize egui's premultiplied meshes onto 1280x720 RGBA8 framebuffer.
            let mut fb = vec![[18u8, 18, 22, 255]; (W * H) as usize];
            let sample_tex = |id: egui::TextureId, u: f32, v: f32| -> [f32; 4] {
                let Some((tw, th, pix)) = textures.get(&id) else {
                    return [1.0, 1.0, 1.0, 1.0];
                };
                let fx = (u.clamp(0.0, 1.0) * (*tw as f32) - 0.5).clamp(0.0, (*tw - 1) as f32);
                let fy = (v.clamp(0.0, 1.0) * (*th as f32) - 0.5).clamp(0.0, (*th - 1) as f32);
                let x0 = fx.floor() as u32;
                let y0 = fy.floor() as u32;
                let x1 = (x0 + 1).min(*tw - 1);
                let y1 = (y0 + 1).min(*th - 1);
                let tx = fx - x0 as f32;
                let ty = fy - y0 as f32;
                let p00 = pix[(y0 * *tw + x0) as usize];
                let p10 = pix[(y0 * *tw + x1) as usize];
                let p01 = pix[(y1 * *tw + x0) as usize];
                let p11 = pix[(y1 * *tw + x1) as usize];
                let mut out = [0.0f32; 4];
                for c in 0..4 {
                    let top = p00[c] as f32 * (1.0 - tx) + p10[c] as f32 * tx;
                    let bot = p01[c] as f32 * (1.0 - tx) + p11[c] as f32 * tx;
                    out[c] = (top * (1.0 - ty) + bot * ty) / 255.0;
                }
                out
            };

            for clipped in final_primitives {
                let egui::epaint::Primitive::Mesh(mesh) = clipped.primitive else {
                    continue;
                };
                let cx0 = (clipped.clip_rect.min.x.floor() as i32).clamp(0, W as i32);
                let cy0 = (clipped.clip_rect.min.y.floor() as i32).clamp(0, H as i32);
                let cx1 = (clipped.clip_rect.max.x.ceil() as i32).clamp(0, W as i32);
                let cy1 = (clipped.clip_rect.max.y.ceil() as i32).clamp(0, H as i32);
                for tri in mesh.indices.chunks_exact(3) {
                    let v0 = mesh.vertices[tri[0] as usize];
                    let v1 = mesh.vertices[tri[1] as usize];
                    let v2 = mesh.vertices[tri[2] as usize];
                    let min_x = v0.pos.x.min(v1.pos.x).min(v2.pos.x).floor() as i32;
                    let max_x = v0.pos.x.max(v1.pos.x).max(v2.pos.x).ceil() as i32;
                    let min_y = v0.pos.y.min(v1.pos.y).min(v2.pos.y).floor() as i32;
                    let max_y = v0.pos.y.max(v1.pos.y).max(v2.pos.y).ceil() as i32;
                    let bx0 = min_x.max(cx0);
                    let bx1 = max_x.min(cx1 - 1);
                    let by0 = min_y.max(cy0);
                    let by1 = max_y.min(cy1 - 1);
                    if bx0 > bx1 || by0 > by1 {
                        continue;
                    }
                    let area = (v1.pos.x - v0.pos.x) * (v2.pos.y - v0.pos.y)
                        - (v2.pos.x - v0.pos.x) * (v1.pos.y - v0.pos.y);
                    if area.abs() < 1e-5 {
                        continue;
                    }
                    let inv_area = 1.0 / area;
                    let c0 = v0.color.to_array();
                    let c1 = v1.color.to_array();
                    let c2 = v2.color.to_array();
                    for py in by0..=by1 {
                        let y = py as f32 + 0.5;
                        for px in bx0..=bx1 {
                            let x = px as f32 + 0.5;
                            let w0 = ((v1.pos.x - x) * (v2.pos.y - y) - (v2.pos.x - x) * (v1.pos.y - y)) * inv_area;
                            let w1 = ((v2.pos.x - x) * (v0.pos.y - y) - (v0.pos.x - x) * (v2.pos.y - y)) * inv_area;
                            let w2 = 1.0 - w0 - w1;
                            if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                                continue;
                            }
                            let u = w0 * v0.uv.x + w1 * v1.uv.x + w2 * v2.uv.x;
                            let v = w0 * v0.uv.y + w1 * v1.uv.y + w2 * v2.uv.y;
                            let tex = sample_tex(mesh.texture_id, u, v);
                            let mut sr = [0.0f32; 4];
                            for i in 0..4 {
                                let vc = (w0 * c0[i] as f32 + w1 * c1[i] as f32 + w2 * c2[i] as f32) / 255.0;
                                sr[i] = vc * tex[i];
                            }
                            // Premultiplied-alpha Porter-Duff over opaque framebuffer.
                            let dst = &mut fb[(py as u32 * W + px as u32) as usize];
                            let inv_a = (1.0 - sr[3]).clamp(0.0, 1.0);
                            dst[0] = ((sr[0] + (dst[0] as f32 / 255.0) * inv_a) * 255.0).round().clamp(0.0, 255.0) as u8;
                            dst[1] = ((sr[1] + (dst[1] as f32 / 255.0) * inv_a) * 255.0).round().clamp(0.0, 255.0) as u8;
                            dst[2] = ((sr[2] + (dst[2] as f32 / 255.0) * inv_a) * 255.0).round().clamp(0.0, 255.0) as u8;
                            dst[3] = 255;
                        }
                    }
                }
            }

            if let Some(parent) = save_to.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let raw: Vec<u8> = fb.into_iter().flat_map(|p| p).collect();
            let img = image::RgbaImage::from_raw(W, H, raw).expect("valid 1280x720 buffer");
            img.save(save_to).expect("saved preview PNG");
        };

        render_scene(true, HudCombatMode::Ground, &out_path);
        if let Some(tab_path) = tab_out_path.as_deref() {
            render_scene(false, HudCombatMode::Ground, tab_path);
        }
        if let Some(air_path) = air_out_path.as_deref() {
            render_scene(true, HudCombatMode::Air, air_path);
        }
        if let Some(air_tab_path) = air_tab_out_path.as_deref() {
            render_scene(false, HudCombatMode::Air, air_tab_path);
        }

        if keep_dir.is_none() {
            let _ = std::fs::remove_dir_all(&cache_dir);
        }
    }

    #[test]
    #[ignore = "renders Audio & Window (Undub) and Community tabs for visual QA"]
    fn render_undub_and_community_tabs() {
        use std::collections::HashMap;
        const W: u32 = 1280;
        const H: u32 = 720;

        let out_dir = std::path::PathBuf::from(
            std::env::var("KIU_QA_OUT_DIR").expect("set KIU_QA_OUT_DIR"),
        );

        let render_tab = |tab: SettingsTab, save_to: &std::path::Path| {
            let ctx = egui::Context::default();
            for candidate in [
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            ] {
                if let Ok(bytes) = std::fs::read(candidate) {
                    let mut fonts = egui::FontDefinitions::default();
                    fonts
                        .font_data
                        .insert("sys_fallback".to_owned(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
                    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                        fonts.families.entry(family).or_default().push("sys_fallback".to_owned());
                    }
                    ctx.set_fonts(fonts);
                    break;
                }
            }
            let mut hud_preview = HudPreviewCache::default();
            let mut settings = Settings::default();
            settings.voice_language = VoiceLanguage::Japanese;
            let mut menus = Menus::default();
            menus.kiu_mode = true;
            menus.settings_open = true;
            menus.settings_anim = 1.0;
            menus.tab_anim = 1.0;
            menus.settings_tab = tab;
            menus.voice_pack.installed = Some(crate::voice_pack::VoicePackMeta {
                source_kind: "Undub ROM (full audio diff)".to_owned(),
                file_count: 1375,
                size_bytes: 375_797_701,
                installed_at_unix: 1_700_000_000,
            });
            menus.voice_pack.pending_delete = Some((
                std::path::PathBuf::from("roms/Kid Icarus Uprising Undub.cia"),
                1_690_764_224,
            ));
            menus.voice_pack.restart_needed = true;

            let mut textures: HashMap<egui::TextureId, (u32, u32, Vec<[u8; 4]>)> = HashMap::new();
            let mut final_primitives = Vec::new();
            for frame in 0..6 {
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(W as f32, H as f32))),
                        time: Some(frame as f64 * 0.15),
                        ..Default::default()
                    },
                    |ui| {
                        let _ = menus.options(ui.ctx(), &mut settings, None, &mut hud_preview);
                    },
                );
                for (id, deltas) in std::mem::take(&mut out.textures_delta.set) {
                    for delta in deltas {
                        let egui::ImageData::Color(img) = delta.image;
                        let (tw, th) = (img.width() as u32, img.height() as u32);
                        if let Some([ox, oy]) = delta.pos {
                            if let Some((ew, _eh, pix)) = textures.get_mut(&id) {
                                for y in 0..th {
                                    for x in 0..tw {
                                        let dst = ((oy as u32 + y) * *ew + (ox as u32 + x)) as usize;
                                        if dst < pix.len() {
                                            pix[dst] = img.pixels[(y * tw + x) as usize].to_array();
                                        }
                                    }
                                }
                            }
                        } else {
                            let pix = img.pixels.iter().map(|c| c.to_array()).collect();
                            textures.insert(id, (tw, th, pix));
                        }
                    }
                }
                let _ = std::mem::take(&mut out.textures_delta.free);
                if frame == 5 {
                    final_primitives = ctx.tessellate(std::mem::take(&mut out.shapes), 1.0);
                }
            }

            let mut fb = vec![[18u8, 18, 22, 255]; (W * H) as usize];
            let sample_tex = |id: egui::TextureId, u: f32, v: f32| -> [f32; 4] {
                let Some((tw, th, pix)) = textures.get(&id) else {
                    return [1.0, 1.0, 1.0, 1.0];
                };
                let fx = (u.clamp(0.0, 1.0) * (*tw as f32) - 0.5).clamp(0.0, (*tw - 1) as f32);
                let fy = (v.clamp(0.0, 1.0) * (*th as f32) - 0.5).clamp(0.0, (*th - 1) as f32);
                let x0 = fx.floor() as u32;
                let y0 = fy.floor() as u32;
                let x1 = (x0 + 1).min(*tw - 1);
                let y1 = (y0 + 1).min(*th - 1);
                let tx = fx - x0 as f32;
                let ty = fy - y0 as f32;
                let p00 = pix[(y0 * *tw + x0) as usize];
                let p10 = pix[(y0 * *tw + x1) as usize];
                let p01 = pix[(y1 * *tw + x0) as usize];
                let p11 = pix[(y1 * *tw + x1) as usize];
                let mut out = [0.0f32; 4];
                for c in 0..4 {
                    let top = p00[c] as f32 * (1.0 - tx) + p10[c] as f32 * tx;
                    let bot = p01[c] as f32 * (1.0 - tx) + p11[c] as f32 * tx;
                    out[c] = (top * (1.0 - ty) + bot * ty) / 255.0;
                }
                out
            };

            for clipped in final_primitives {
                let egui::epaint::Primitive::Mesh(mesh) = clipped.primitive else {
                    continue;
                };
                let cx0 = (clipped.clip_rect.min.x.floor() as i32).clamp(0, W as i32);
                let cy0 = (clipped.clip_rect.min.y.floor() as i32).clamp(0, H as i32);
                let cx1 = (clipped.clip_rect.max.x.ceil() as i32).clamp(0, W as i32);
                let cy1 = (clipped.clip_rect.max.y.ceil() as i32).clamp(0, H as i32);
                for tri in mesh.indices.chunks_exact(3) {
                    let v0 = mesh.vertices[tri[0] as usize];
                    let v1 = mesh.vertices[tri[1] as usize];
                    let v2 = mesh.vertices[tri[2] as usize];
                    let bx0 = (v0.pos.x.min(v1.pos.x).min(v2.pos.x).floor() as i32).max(cx0);
                    let bx1 = (v0.pos.x.max(v1.pos.x).max(v2.pos.x).ceil() as i32).min(cx1 - 1);
                    let by0 = (v0.pos.y.min(v1.pos.y).min(v2.pos.y).floor() as i32).max(cy0);
                    let by1 = (v0.pos.y.max(v1.pos.y).max(v2.pos.y).ceil() as i32).min(cy1 - 1);
                    if bx0 > bx1 || by0 > by1 {
                        continue;
                    }
                    let area = (v1.pos.x - v0.pos.x) * (v2.pos.y - v0.pos.y)
                        - (v2.pos.x - v0.pos.x) * (v1.pos.y - v0.pos.y);
                    if area.abs() < 1e-5 {
                        continue;
                    }
                    let inv_area = 1.0 / area;
                    let c0 = v0.color.to_array();
                    let c1 = v1.color.to_array();
                    let c2 = v2.color.to_array();
                    for py in by0..=by1 {
                        let y = py as f32 + 0.5;
                        for px in bx0..=bx1 {
                            let x = px as f32 + 0.5;
                            let w0 = ((v1.pos.x - x) * (v2.pos.y - y) - (v2.pos.x - x) * (v1.pos.y - y)) * inv_area;
                            let w1 = ((v2.pos.x - x) * (v0.pos.y - y) - (v0.pos.x - x) * (v2.pos.y - y)) * inv_area;
                            let w2 = 1.0 - w0 - w1;
                            if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                                continue;
                            }
                            let u = w0 * v0.uv.x + w1 * v1.uv.x + w2 * v2.uv.x;
                            let v = w0 * v0.uv.y + w1 * v1.uv.y + w2 * v2.uv.y;
                            let tex = sample_tex(mesh.texture_id, u, v);
                            let mut sr = [0.0f32; 4];
                            for i in 0..4 {
                                let vc = (w0 * c0[i] as f32 + w1 * c1[i] as f32 + w2 * c2[i] as f32) / 255.0;
                                sr[i] = vc * tex[i];
                            }
                            let dst = &mut fb[(py as u32 * W + px as u32) as usize];
                            let inv_a = (1.0 - sr[3]).clamp(0.0, 1.0);
                            dst[0] = ((sr[0] + (dst[0] as f32 / 255.0) * inv_a) * 255.0).round().clamp(0.0, 255.0) as u8;
                            dst[1] = ((sr[1] + (dst[1] as f32 / 255.0) * inv_a) * 255.0).round().clamp(0.0, 255.0) as u8;
                            dst[2] = ((sr[2] + (dst[2] as f32 / 255.0) * inv_a) * 255.0).round().clamp(0.0, 255.0) as u8;
                            dst[3] = 255;
                        }
                    }
                }
            }
            let raw: Vec<u8> = fb.into_iter().flat_map(|p| p).collect();
            image::RgbaImage::from_raw(W, H, raw)
                .expect("valid buffer")
                .save(save_to)
                .expect("saved QA PNG");
        };

        render_tab(SettingsTab::Graphics, &out_dir.join("qa_tab_01_graphics.png"));
        render_tab(SettingsTab::Hud, &out_dir.join("qa_tab_02_hud.png"));
        render_tab(SettingsTab::AudioWindow, &out_dir.join("qa_tab_03_audio.png"));
        render_tab(SettingsTab::Controls, &out_dir.join("qa_tab_04_controls.png"));
        render_tab(SettingsTab::Controller, &out_dir.join("qa_tab_05_controller.png"));
        render_tab(SettingsTab::Mods, &out_dir.join("qa_tab_06_mods.png"));
        render_tab(SettingsTab::System, &out_dir.join("qa_tab_07_system.png"));
        render_tab(SettingsTab::Community, &out_dir.join("qa_tab_08_community.png"));
    }

    #[cfg(not(target_os = "horizon"))]
    #[test]
    fn achievements_modal_renders_cleanly_within_viewport() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0));
        let ctx = egui::Context::default();
        let mut menus = Menus::default();
        let mut settings = Settings::default();
        menus.kiu_mode = true;
        menus.achievements_open = true;
        menus.achievements.store.seed_for_ui_preview();
        for _ in 0..2 {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    let _ = menus.achievements_modal(ui.ctx(), &mut settings);
                },
            )
            .drop_without_applying_deltas();
        }
        let rect = ctx
            .memory(|m| m.area_rect(egui::Id::new("kiu achievements")))
            .expect("achievements modal should render");
        assert!(screen.contains_rect(rect), "achievements modal {rect:?} overflowed {screen:?}");
    }

    #[cfg(not(target_os = "horizon"))]
    #[test]
    #[ignore = "renders Achievements tab, High Scores sub-view, and top-right parchment toast PNGs for visual QA"]
    fn render_achievements_ui_and_toast_qa() {
        use std::collections::HashMap;
        use crate::achievements::{by_event, AchievementFilter, ActiveToastFrame, ToastEntry};

        const W: u32 = 1280;
        const H: u32 = 720;

        let out_dir = std::path::PathBuf::from(
            std::env::var("KIU_QA_OUT_DIR").expect("set KIU_QA_OUT_DIR"),
        );
        std::fs::create_dir_all(&out_dir).expect("create KIU_QA_OUT_DIR");

        let rasterize_egui = |bg: [u8; 4], save_to: &std::path::Path, mut draw_fn: Box<dyn FnMut(&egui::Context)>| {
            let ctx = egui::Context::default();
            for candidate in [
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            ] {
                if let Ok(bytes) = std::fs::read(candidate) {
                    let mut fonts = egui::FontDefinitions::default();
                    fonts
                        .font_data
                        .insert("sys_fallback".to_owned(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
                    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                        fonts.families.entry(family).or_default().push("sys_fallback".to_owned());
                    }
                    ctx.set_fonts(fonts);
                    break;
                }
            }
            let mut textures: HashMap<egui::TextureId, (u32, u32, Vec<[u8; 4]>)> = HashMap::new();
            let mut final_primitives = Vec::new();
            for frame in 0..5 {
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(W as f32, H as f32))),
                        time: Some(frame as f64 * 0.15),
                        ..Default::default()
                    },
                    |ui| draw_fn(ui.ctx()),
                );
                for (id, deltas) in std::mem::take(&mut out.textures_delta.set) {
                    for delta in deltas {
                        let egui::ImageData::Color(img) = delta.image;
                        let (tw, th) = (img.width() as u32, img.height() as u32);
                        if let Some([ox, oy]) = delta.pos {
                            if let Some((ew, _eh, pix)) = textures.get_mut(&id) {
                                for y in 0..th {
                                    for x in 0..tw {
                                        let dst = ((oy as u32 + y) * *ew + (ox as u32 + x)) as usize;
                                        if dst < pix.len() {
                                            pix[dst] = img.pixels[(y * tw + x) as usize].to_array();
                                        }
                                    }
                                }
                            }
                        } else {
                            let pix = img.pixels.iter().map(|c| c.to_array()).collect();
                            textures.insert(id, (tw, th, pix));
                        }
                    }
                }
                let _ = std::mem::take(&mut out.textures_delta.free);
                if frame == 4 {
                    final_primitives = ctx.tessellate(std::mem::take(&mut out.shapes), 1.0);
                }
            }

            let mut fb = vec![bg; (W * H) as usize];
            let sample_tex = |id: egui::TextureId, u: f32, v: f32| -> [f32; 4] {
                let Some((tw, th, pix)) = textures.get(&id) else {
                    return [1.0, 1.0, 1.0, 1.0];
                };
                let fx = (u.clamp(0.0, 1.0) * (*tw as f32) - 0.5).clamp(0.0, (*tw - 1) as f32);
                let fy = (v.clamp(0.0, 1.0) * (*th as f32) - 0.5).clamp(0.0, (*th - 1) as f32);
                let x0 = fx.floor() as u32;
                let y0 = fy.floor() as u32;
                let x1 = (x0 + 1).min(*tw - 1);
                let y1 = (y0 + 1).min(*th - 1);
                let tx = fx - x0 as f32;
                let ty = fy - y0 as f32;
                let p00 = pix[(y0 * *tw + x0) as usize];
                let p10 = pix[(y0 * *tw + x1) as usize];
                let p01 = pix[(y1 * *tw + x0) as usize];
                let p11 = pix[(y1 * *tw + x1) as usize];
                let mut out = [0.0f32; 4];
                for c in 0..4 {
                    let top = p00[c] as f32 * (1.0 - tx) + p10[c] as f32 * tx;
                    let bot = p01[c] as f32 * (1.0 - tx) + p11[c] as f32 * tx;
                    out[c] = (top * (1.0 - ty) + bot * ty) / 255.0;
                }
                out
            };

            for clipped in final_primitives {
                let egui::epaint::Primitive::Mesh(mesh) = clipped.primitive else {
                    continue;
                };
                let cx0 = (clipped.clip_rect.min.x.floor() as i32).clamp(0, W as i32);
                let cy0 = (clipped.clip_rect.min.y.floor() as i32).clamp(0, H as i32);
                let cx1 = (clipped.clip_rect.max.x.ceil() as i32).clamp(0, W as i32);
                let cy1 = (clipped.clip_rect.max.y.ceil() as i32).clamp(0, H as i32);
                for tri in mesh.indices.chunks_exact(3) {
                    let v0 = mesh.vertices[tri[0] as usize];
                    let v1 = mesh.vertices[tri[1] as usize];
                    let v2 = mesh.vertices[tri[2] as usize];
                    let bx0 = (v0.pos.x.min(v1.pos.x).min(v2.pos.x).floor() as i32).max(cx0);
                    let bx1 = (v0.pos.x.max(v1.pos.x).max(v2.pos.x).ceil() as i32).min(cx1 - 1);
                    let by0 = (v0.pos.y.min(v1.pos.y).min(v2.pos.y).floor() as i32).max(cy0);
                    let by1 = (v0.pos.y.max(v1.pos.y).max(v2.pos.y).ceil() as i32).min(cy1 - 1);
                    if bx0 > bx1 || by0 > by1 {
                        continue;
                    }
                    let area = (v1.pos.x - v0.pos.x) * (v2.pos.y - v0.pos.y)
                        - (v2.pos.x - v0.pos.x) * (v1.pos.y - v0.pos.y);
                    if area.abs() < 1e-5 {
                        continue;
                    }
                    let inv_area = 1.0 / area;
                    let c0 = v0.color.to_array();
                    let c1 = v1.color.to_array();
                    let c2 = v2.color.to_array();
                    for py in by0..=by1 {
                        let y = py as f32 + 0.5;
                        for px in bx0..=bx1 {
                            let x = px as f32 + 0.5;
                            let w0 = ((v1.pos.x - x) * (v2.pos.y - y) - (v2.pos.x - x) * (v1.pos.y - y)) * inv_area;
                            let w1 = ((v2.pos.x - x) * (v0.pos.y - y) - (v0.pos.x - x) * (v2.pos.y - y)) * inv_area;
                            let w2 = 1.0 - w0 - w1;
                            if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                                continue;
                            }
                            let u = w0 * v0.uv.x + w1 * v1.uv.x + w2 * v2.uv.x;
                            let v = w0 * v0.uv.y + w1 * v1.uv.y + w2 * v2.uv.y;
                            let tex = sample_tex(mesh.texture_id, u, v);
                            let mut sr = [0.0f32; 4];
                            for i in 0..4 {
                                let vc = (w0 * c0[i] as f32 + w1 * c1[i] as f32 + w2 * c2[i] as f32) / 255.0;
                                sr[i] = vc * tex[i];
                            }
                            let dst = &mut fb[(py as u32 * W + px as u32) as usize];
                            let inv_a = (1.0 - sr[3]).clamp(0.0, 1.0);
                            dst[0] = ((sr[0] + (dst[0] as f32 / 255.0) * inv_a) * 255.0).round().clamp(0.0, 255.0) as u8;
                            dst[1] = ((sr[1] + (dst[1] as f32 / 255.0) * inv_a) * 255.0).round().clamp(0.0, 255.0) as u8;
                            dst[2] = ((sr[2] + (dst[2] as f32 / 255.0) * inv_a) * 255.0).round().clamp(0.0, 255.0) as u8;
                            dst[3] = 255;
                        }
                    }
                }
            }
            let raw: Vec<u8> = fb.into_iter().flat_map(|p| p).collect();
            image::RgbaImage::from_raw(W, H, raw)
                .expect("valid buffer")
                .save(save_to)
                .expect("saved QA PNG");
        };

        // 1. Escape Pause menu showing Achievements | Camera Image and Multiplayer | Change ROM...
        {
            let mut menus = Menus::default();
            menus.kiu_mode = true;
            menus.menu_open = true;
            rasterize_egui(
                [22, 26, 36, 255],
                &out_dir.join("pause_menu.png"),
                Box::new(move |ctx| {
                    egui::Area::new(egui::Id::new("qa_pause_host")).show(ctx, |ui| {
                        let mut qa_slots: [Option<String>; 9] = std::array::from_fn(|_| None);
                        qa_slots[0] = Some("saved 2m ago".to_owned());
                        let _ = menus.game(
                            ui,
                            "Kid Icarus: Uprising",
                            Some(60.0),
                            true,
                            false,
                            &[],
                            &qa_slots,
                        );
                    });
                }),
            );
        }

        // Optional portrait stamp cache directory (extracted from user's local KIU ROM for QA)
        let stamp_cache_dir = std::env::var("KIU_STAMP_CACHE_DIR")
            .ok()
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_dir());

        // 2. Dedicated KIU parchment ACHIEVEMENTS modal (Story view showcasing character portrait stamps)
        {
            let mut settings = Settings::default();
            let mut menus = Menus::default();
            menus.kiu_mode = true;
            menus.achievements_open = true;
            menus.achievements.store.seed_for_ui_preview();
            menus.achievements.icons.set_cache_dir(stamp_cache_dir.clone());
            menus.achievements.filter = AchievementFilter::Story;
            rasterize_egui(
                [22, 26, 36, 255],
                &out_dir.join("achievements_story.png"),
                Box::new(move |ctx| {
                    let _ = menus.achievements_modal(ctx, &mut settings);
                }),
            );
        }

        // 3. Dedicated KIU parchment ACHIEVEMENTS modal (Treasure Hunt / harmonized vector icons)
        {
            let mut settings = Settings::default();
            let mut menus = Menus::default();
            menus.kiu_mode = true;
            menus.achievements_open = true;
            menus.achievements.store.seed_for_ui_preview();
            menus.achievements.icons.set_cache_dir(stamp_cache_dir.clone());
            menus.achievements.filter = AchievementFilter::TreasureHunt;
            rasterize_egui(
                [22, 26, 36, 255],
                &out_dir.join("achievements_tab.png"),
                Box::new(move |ctx| {
                    let _ = menus.achievements_modal(ctx, &mut settings);
                }),
            );
        }

        // 4. Dedicated KIU parchment ACHIEVEMENTS modal (High Scores sub-view)
        {
            let mut settings = Settings::default();
            let mut menus = Menus::default();
            menus.kiu_mode = true;
            menus.achievements_open = true;
            menus.achievements.store.seed_for_ui_preview();
            menus.achievements.icons.set_cache_dir(stamp_cache_dir.clone());
            menus.achievements.filter = AchievementFilter::HighScores;
            rasterize_egui(
                [22, 26, 36, 255],
                &out_dir.join("achievements_high_scores.png"),
                Box::new(move |ctx| {
                    let _ = menus.achievements_modal(ctx, &mut settings);
                }),
            );
        }

        // 5. Top-right KIU parchment slide-out toast over gameplay viewport (with Medusa portrait stamp!)
        {
            let def = by_event("ch09_clear").unwrap();
            let frame = ActiveToastFrame {
                entry: ToastEntry { def, ranked: true },
                slide: 1.0,
                alpha: 1.0,
            };
            let mut icon_cache = crate::achievements::AchievementIconCache::default();
            icon_cache.set_cache_dir(stamp_cache_dir);
            rasterize_egui(
                [36, 62, 102, 255],
                &out_dir.join("achievement_toast.png"),
                Box::new(move |ctx| {
                    paint_achievement_toast(ctx, frame, Some(&mut icon_cache));
                }),
            );
        }
    }

    #[test]
    fn hud_designer_subtitles_scale_offset_and_reset() {
        let mut hud = HudSettings::default();
        let empty_tex = ResolvedHudTextures {
            is_rom_extracted: false,
            backdrop: None,
            health: None,
            score: None,
            counters: None,
            powers: None,
            air_orbs: None,
            buffs: None,
            item_card: None,
            portrait_left: None,
            portrait_right: None,
        };

        for mode in [HudCombatMode::Ground, HudCombatMode::Air] {
            assert!(EditorWidget::for_mode(mode).contains(&EditorWidget::Subtitles));
            assert!(EditorWidget::toggle_order(mode).contains(&EditorWidget::Subtitles));
            assert!(EditorWidget::Subtitles.is_movable());
            assert!(EditorWidget::Subtitles.is_visible_in(&hud, mode));
            assert!((EditorWidget::Subtitles.scale_in(&hud, mode) - 1.0).abs() < 1e-6);

            let base_layout = HudPreviewLayout::compute(&hud, mode, &empty_tex);
            EditorWidget::Subtitles.set_scale_in(&mut hud, mode, 1.35);
            let scaled_layout = HudPreviewLayout::compute(&hud, mode, &empty_tex);
            assert!(
                (scaled_layout.subtitles[2] / base_layout.subtitles[2] - 1.35).abs() < 1e-3,
                "subtitle preview width must scale live by 1.35x"
            );
            assert!(
                (scaled_layout.subtitles[3] / base_layout.subtitles[3] - 1.35).abs() < 1e-3,
                "subtitle preview height must scale live by 1.35x"
            );

            // Corner resize keeps Subtitles centered (no position shift) and updates scale cleanly.
            let [rx, ry, rw, rh] = scaled_layout.subtitles;
            let (new_scale, new_pos) = compute_corner_resize(
                EditorWidget::Subtitles,
                ResizeCorner::NE,
                false,
                scaled_layout.subtitles,
                1.35,
                [rx + rw + 16.0, ry - 8.0],
            );
            assert!(new_scale > 1.35 && new_scale <= HudSettings::SUBTITLE_SCALE_MAX);
            assert!(new_pos.is_none());

            // Dragging updates subtitle_offset and round-trips through HudPreviewLayout.
            EditorWidget::Subtitles.set_custom_screen_pos_in(
                &mut hud,
                mode,
                [rx + 18.0, ry - 24.0],
                [rw, rh],
            );
            let moved_layout = HudPreviewLayout::compute(&hud, mode, &empty_tex);
            assert!((moved_layout.subtitles[0] - (rx + 18.0)).abs() < 0.5);
            assert!((moved_layout.subtitles[1] - (ry - 24.0)).abs() < 0.5);

            // Reset Element restores 100% scale and Bottom-Center (0, 0) offset.
            EditorWidget::Subtitles.reset_element_in(&mut hud, mode);
            assert!((EditorWidget::Subtitles.scale_in(&hud, mode) - 1.0).abs() < 1e-6);
            assert_eq!(EditorWidget::Subtitles.position_readout_in(&hud, mode), "Bottom-Center");
        }
    }

    #[test]
    fn hud_designer_power_label_move_color_and_reset() {
        let mut hud = HudSettings::default();
        let empty_tex = ResolvedHudTextures {
            is_rom_extracted: false,
            backdrop: None,
            health: None,
            score: None,
            counters: None,
            powers: None,
            air_orbs: None,
            buffs: None,
            item_card: None,
            portrait_left: None,
            portrait_right: None,
        };

        assert!(EditorWidget::for_mode(HudCombatMode::Ground).contains(&EditorWidget::PowerLabel));
        assert!(EditorWidget::toggle_order(HudCombatMode::Ground).contains(&EditorWidget::PowerLabel));
        assert!(!EditorWidget::for_mode(HudCombatMode::Air).contains(&EditorWidget::PowerLabel));
        assert!(EditorWidget::PowerLabel.is_movable_in(&hud, HudCombatMode::Ground));
        assert!(!EditorWidget::PowerLabel.is_resizable());
        assert!(EditorWidget::PowerLabel.is_visible_in(&hud, HudCombatMode::Ground));

        // Dragging updates power_label_offset and roundtrips through HudPreviewLayout.
        let base_layout = HudPreviewLayout::compute(&hud, HudCombatMode::Ground, &empty_tex);
        let [rx, ry, rw, rh] = base_layout.power_label;
        EditorWidget::PowerLabel.set_custom_screen_pos_in(
            &mut hud,
            HudCombatMode::Ground,
            [rx + 36.0, ry - 40.0],
            [rw, rh],
        );
        let moved_layout = HudPreviewLayout::compute(&hud, HudCombatMode::Ground, &empty_tex);
        assert!((moved_layout.power_label[0] - (rx + 36.0)).abs() < 0.75);
        assert!((moved_layout.power_label[1] - (ry - 40.0)).abs() < 0.75);

        // Toggling visibility hides PowerLabel (`Off`) and toggling back restores `Bottom`.
        EditorWidget::PowerLabel.toggle_visible_in(&mut hud, HudCombatMode::Ground);
        assert_eq!(hud.power_label, HudPowerLabel::Off);
        assert!(!EditorWidget::PowerLabel.is_visible_in(&hud, HudCombatMode::Ground));
        EditorWidget::PowerLabel.toggle_visible_in(&mut hud, HudCombatMode::Ground);
        assert_eq!(hud.power_label, HudPowerLabel::Bottom);
        assert!(EditorWidget::PowerLabel.is_visible_in(&hud, HudCombatMode::Ground));

        // Reset Element restores offset and color back to defaults.
        hud.power_label_color = [135, 232, 255];
        EditorWidget::PowerLabel.reset_element_in(&mut hud, HudCombatMode::Ground);
        assert_eq!(hud.power_label_offset, [0.0, 0.0]);
        assert_eq!(hud.power_label_color, [255, 255, 255]);
        assert_eq!(
            EditorWidget::PowerLabel.position_readout_in(&hud, HudCombatMode::Ground),
            "Bottom-Center"
        );
    }

    #[test]
    #[ignore = "renders HUD Designer with Subtitles selected at 135% scale for visual QA"]
    fn render_hud_designer_text_scale_qa() {
        use std::collections::HashMap;
        use std::path::PathBuf;
        const W: u32 = 1280;
        const H: u32 = 720;

        let out_path = PathBuf::from(
            std::env::var("KIU_TEXT_SCALE_OUT").expect("set KIU_TEXT_SCALE_OUT to output PNG path"),
        );
        let cache_dir = std::env::var("KIU_TEXT_SCALE_CACHE_DIR").ok().map(PathBuf::from);
        let mut hud_preview = match cache_dir.as_deref() {
            Some(dir) if dir.is_dir() => HudPreviewCache::load_from_cache_dir(dir),
            _ => HudPreviewCache::default(),
        };

        let ctx = egui::Context::default();
        for candidate in [
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        ] {
            if let Ok(bytes) = std::fs::read(candidate) {
                let mut fonts = egui::FontDefinitions::default();
                fonts
                    .font_data
                    .insert("sys_fallback".to_owned(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
                for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                    fonts.families.entry(family).or_default().push("sys_fallback".to_owned());
                }
                ctx.set_fonts(fonts);
                break;
            }
        }

        // Pre-select Subtitles at 135% scale so the QA screenshot showcases the bounding box,
        // live scaled 2-line KIU dialogue text, and the Subtitles Text scale inspector!
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::new("kiu_hud_editor_state"),
                HudEditorState {
                    selected: Some(EditorWidget::Subtitles),
                    ..HudEditorState::default()
                },
            );
        });

        let mut settings = Settings::default();
        settings.hud.subtitle_scale = 1.35;
        settings.hud.preset = settings.hud.detect_preset();

        let mut menus = Menus::default();
        menus.kiu_mode = true;
        menus.settings_open = true;
        menus.settings_anim = 1.0;
        menus.settings_tab = SettingsTab::Hud;
        menus.hud_editor_open = true;
        menus.hud_combat_mode = HudCombatMode::Ground;

        let mut textures: HashMap<egui::TextureId, (u32, u32, Vec<[u8; 4]>)> = HashMap::new();
        let mut final_primitives = Vec::new();
        for frame in 0..6 {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(W as f32, H as f32))),
                    time: Some(frame as f64 * 0.15),
                    ..Default::default()
                },
                |ui| {
                    let _ = menus.options(ui.ctx(), &mut settings, None, &mut hud_preview);
                },
            );
            for (id, deltas) in std::mem::take(&mut out.textures_delta.set) {
                for delta in deltas {
                    let egui::ImageData::Color(img) = delta.image;
                    let (tw, th) = (img.width() as u32, img.height() as u32);
                    if let Some([ox, oy]) = delta.pos {
                        if let Some((ew, _eh, pix)) = textures.get_mut(&id) {
                            for y in 0..th {
                                for x in 0..tw {
                                    let dst = ((oy as u32 + y) * *ew + (ox as u32 + x)) as usize;
                                    if dst < pix.len() {
                                        pix[dst] = img.pixels[(y * tw + x) as usize].to_array();
                                    }
                                }
                            }
                        }
                    } else {
                        let pix = img.pixels.iter().map(|c| c.to_array()).collect();
                        textures.insert(id, (tw, th, pix));
                    }
                }
            }
            let _ = std::mem::take(&mut out.textures_delta.free);
            if frame == 5 {
                final_primitives = ctx.tessellate(std::mem::take(&mut out.shapes), 1.0);
            }
        }

        let mut fb = vec![[18u8, 18, 22, 255]; (W * H) as usize];
        let sample_tex = |id: egui::TextureId, u: f32, v: f32| -> [f32; 4] {
            let Some((tw, th, pix)) = textures.get(&id) else {
                return [1.0, 1.0, 1.0, 1.0];
            };
            let fx = (u.clamp(0.0, 1.0) * (*tw as f32) - 0.5).clamp(0.0, (*tw - 1) as f32);
            let fy = (v.clamp(0.0, 1.0) * (*th as f32) - 0.5).clamp(0.0, (*th - 1) as f32);
            let x0 = fx.floor() as u32;
            let y0 = fy.floor() as u32;
            let x1 = (x0 + 1).min(*tw - 1);
            let y1 = (y0 + 1).min(*th - 1);
            let tx = fx - x0 as f32;
            let ty = fy - y0 as f32;
            let p00 = pix[(y0 * *tw + x0) as usize];
            let p10 = pix[(y0 * *tw + x1) as usize];
            let p01 = pix[(y1 * *tw + x0) as usize];
            let p11 = pix[(y1 * *tw + x1) as usize];
            let mut out = [0.0f32; 4];
            for c in 0..4 {
                let top = p00[c] as f32 * (1.0 - tx) + p10[c] as f32 * tx;
                let bot = p01[c] as f32 * (1.0 - tx) + p11[c] as f32 * tx;
                out[c] = (top * (1.0 - ty) + bot * ty) / 255.0;
            }
            out
        };

        for clipped in final_primitives {
            let egui::epaint::Primitive::Mesh(mesh) = clipped.primitive else {
                continue;
            };
            let cx0 = (clipped.clip_rect.min.x.floor() as i32).clamp(0, W as i32);
            let cy0 = (clipped.clip_rect.min.y.floor() as i32).clamp(0, H as i32);
            let cx1 = (clipped.clip_rect.max.x.ceil() as i32).clamp(0, W as i32);
            let cy1 = (clipped.clip_rect.max.y.ceil() as i32).clamp(0, H as i32);
            for tri in mesh.indices.chunks_exact(3) {
                let v0 = mesh.vertices[tri[0] as usize];
                let v1 = mesh.vertices[tri[1] as usize];
                let v2 = mesh.vertices[tri[2] as usize];
                let min_x = v0.pos.x.min(v1.pos.x).min(v2.pos.x).floor() as i32;
                let max_x = v0.pos.x.max(v1.pos.x).max(v2.pos.x).ceil() as i32;
                let min_y = v0.pos.y.min(v1.pos.y).min(v2.pos.y).floor() as i32;
                let max_y = v0.pos.y.max(v1.pos.y).max(v2.pos.y).ceil() as i32;
                let bx0 = min_x.max(cx0);
                let bx1 = max_x.min(cx1 - 1);
                let by0 = min_y.max(cy0);
                let by1 = max_y.min(cy1 - 1);
                if bx0 > bx1 || by0 > by1 {
                    continue;
                }
                let area = (v1.pos.x - v0.pos.x) * (v2.pos.y - v0.pos.y)
                    - (v2.pos.x - v0.pos.x) * (v1.pos.y - v0.pos.y);
                if area.abs() < 1e-5 {
                    continue;
                }
                let inv_area = 1.0 / area;
                let c0 = v0.color.to_array();
                let c1 = v1.color.to_array();
                let c2 = v2.color.to_array();
                for py in by0..=by1 {
                    let y = py as f32 + 0.5;
                    for px in bx0..=bx1 {
                        let x = px as f32 + 0.5;
                        let w0 = ((v1.pos.x - x) * (v2.pos.y - y) - (v2.pos.x - x) * (v1.pos.y - y)) * inv_area;
                        let w1 = ((v2.pos.x - x) * (v0.pos.y - y) - (v0.pos.x - x) * (v2.pos.y - y)) * inv_area;
                        let w2 = 1.0 - w0 - w1;
                        if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                            continue;
                        }
                        let u = w0 * v0.uv.x + w1 * v1.uv.x + w2 * v2.uv.x;
                        let v = w0 * v0.uv.y + w1 * v1.uv.y + w2 * v2.uv.y;
                        let tex = sample_tex(mesh.texture_id, u, v);
                        let mut sr = [0.0f32; 4];
                        for i in 0..4 {
                            let vc = (w0 * c0[i] as f32 + w1 * c1[i] as f32 + w2 * c2[i] as f32) / 255.0;
                            sr[i] = vc * tex[i];
                        }
                        let dst = &mut fb[(py as u32 * W + px as u32) as usize];
                        let inv_a = (1.0 - sr[3]).clamp(0.0, 1.0);
                        dst[0] = ((sr[0] + (dst[0] as f32 / 255.0) * inv_a) * 255.0).round().clamp(0.0, 255.0) as u8;
                        dst[1] = ((sr[1] + (dst[1] as f32 / 255.0) * inv_a) * 255.0).round().clamp(0.0, 255.0) as u8;
                        dst[2] = ((sr[2] + (dst[2] as f32 / 255.0) * inv_a) * 255.0).round().clamp(0.0, 255.0) as u8;
                        dst[3] = 255;
                    }
                }
            }
        }

        if let Some(parent) = out_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let raw: Vec<u8> = fb.into_iter().flat_map(|p| p).collect();
        let img = image::RgbaImage::from_raw(W, H, raw).expect("valid 1280x720 buffer");
        img.save(&out_path).expect("saved QA HUD Designer PNG");
    }

    #[test]
    #[ignore = "renders HUD Designer with Power Name selected and tinted text + HUD tab presets for visual QA"]
    fn render_hud_power_label_and_presets_qa() {
        use std::collections::HashMap;
        use std::path::PathBuf;
        const W: u32 = 1280;
        const H: u32 = 720;

        let out_dir = PathBuf::from(
            std::env::var("KIU_PRESETS_QA_DIR").expect("set KIU_PRESETS_QA_DIR to output directory"),
        );
        let _ = std::fs::create_dir_all(&out_dir);

        let render_scene = |out_file: &std::path::Path,
                            hud_editor: bool,
                            scroll_y: f32,
                            selected: Option<EditorWidget>| {
            let ctx = egui::Context::default();
            for candidate in [
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            ] {
                if let Ok(bytes) = std::fs::read(candidate) {
                    let mut fonts = egui::FontDefinitions::default();
                    fonts
                        .font_data
                        .insert("sys_fallback".to_owned(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
                    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                        fonts.families.entry(family).or_default().push("sys_fallback".to_owned());
                    }
                    ctx.set_fonts(fonts);
                    break;
                }
            }
            if let Some(sel) = selected {
                ctx.data_mut(|d| {
                    d.insert_temp(
                        egui::Id::new("kiu_hud_editor_state"),
                        HudEditorState { selected: Some(sel), ..HudEditorState::default() },
                    );
                });
            }

            let mut settings = Settings::default();
            settings.hud.subtitle_color = [255, 224, 102];
            settings.hud.power_label_color = [135, 232, 255];
            settings.hud.power_label_offset = [34.0, -44.0];
            settings.hud.sync_preset();

            let mut menus = Menus::default();
            menus.kiu_mode = true;
            menus.settings_open = true;
            menus.settings_anim = 1.0;
            menus.settings_tab = SettingsTab::Hud;
            menus.hud_editor_open = hud_editor;
            menus.hud_combat_mode = HudCombatMode::Ground;
            let mut hud_preview = HudPreviewCache::default();

            let mut textures: HashMap<egui::TextureId, (u32, u32, Vec<[u8; 4]>)> = HashMap::new();
            let mut final_primitives = Vec::new();
            for frame in 0..7 {
                let mut input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(W as f32, H as f32))),
                    time: Some(frame as f64 * 0.15),
                    ..Default::default()
                };
                if scroll_y != 0.0 && (2..=5).contains(&frame) {
                    input.events.push(egui::Event::PointerMoved(pos2(640.0, 420.0)));
                    input.events.push(egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: vec2(0.0, scroll_y),
                        phase: egui::TouchPhase::Move,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
                let mut out = ctx.run_ui(input, |ui| {
                    let _ = menus.options(ui.ctx(), &mut settings, None, &mut hud_preview);
                });
                for (id, deltas) in std::mem::take(&mut out.textures_delta.set) {
                    for delta in deltas {
                        let egui::ImageData::Color(img) = delta.image;
                        let (tw, th) = (img.width() as u32, img.height() as u32);
                        if let Some([ox, oy]) = delta.pos {
                            if let Some((ew, _eh, pix)) = textures.get_mut(&id) {
                                for y in 0..th {
                                    for x in 0..tw {
                                        let src = img.pixels[(y * tw + x) as usize].to_array();
                                        let idx = ((oy as u32 + y) * *ew + (ox as u32 + x)) as usize;
                                        if idx < pix.len() {
                                            pix[idx] = src;
                                        }
                                    }
                                }
                            }
                        } else {
                            let pix: Vec<[u8; 4]> = img.pixels.iter().map(|c| c.to_array()).collect();
                            textures.insert(id, (tw, th, pix));
                        }
                    }
                }
                let _ = std::mem::take(&mut out.textures_delta.free);
                if frame == 6 {
                    final_primitives = ctx.tessellate(std::mem::take(&mut out.shapes), 1.0);
                }
            }

            let mut fb = vec![[22u8, 26, 36, 255]; (W * H) as usize];
            let sample_tex = |id: egui::TextureId, u: f32, v: f32| -> [f32; 4] {
                let Some((tw, th, pix)) = textures.get(&id) else {
                    return [1.0, 1.0, 1.0, 1.0];
                };
                let fx = (u.clamp(0.0, 1.0) * (*tw as f32) - 0.5).clamp(0.0, (*tw - 1) as f32);
                let fy = (v.clamp(0.0, 1.0) * (*th as f32) - 0.5).clamp(0.0, (*th - 1) as f32);
                let x0 = fx.floor() as u32;
                let y0 = fy.floor() as u32;
                let x1 = (x0 + 1).min(*tw - 1);
                let y1 = (y0 + 1).min(*th - 1);
                let tx = fx - x0 as f32;
                let ty = fy - y0 as f32;
                let p00 = pix[(y0 * *tw + x0) as usize];
                let p10 = pix[(y0 * *tw + x1) as usize];
                let p01 = pix[(y1 * *tw + x0) as usize];
                let p11 = pix[(y1 * *tw + x1) as usize];
                let mut out = [0.0f32; 4];
                for c in 0..4 {
                    let top = p00[c] as f32 * (1.0 - tx) + p10[c] as f32 * tx;
                    let bot = p01[c] as f32 * (1.0 - tx) + p11[c] as f32 * tx;
                    out[c] = (top * (1.0 - ty) + bot * ty) / 255.0;
                }
                out
            };

            for clipped in final_primitives {
                let egui::epaint::Primitive::Mesh(mesh) = clipped.primitive else {
                    continue;
                };
                let cx0 = (clipped.clip_rect.min.x.floor() as i32).clamp(0, W as i32);
                let cy0 = (clipped.clip_rect.min.y.floor() as i32).clamp(0, H as i32);
                let cx1 = (clipped.clip_rect.max.x.ceil() as i32).clamp(0, W as i32);
                let cy1 = (clipped.clip_rect.max.y.ceil() as i32).clamp(0, H as i32);
                for tri in mesh.indices.chunks_exact(3) {
                    let v0 = mesh.vertices[tri[0] as usize];
                    let v1 = mesh.vertices[tri[1] as usize];
                    let v2 = mesh.vertices[tri[2] as usize];
                    let bx0 = (v0.pos.x.min(v1.pos.x).min(v2.pos.x).floor() as i32).max(cx0);
                    let bx1 = (v0.pos.x.max(v1.pos.x).max(v2.pos.x).ceil() as i32).min(cx1 - 1);
                    let by0 = (v0.pos.y.min(v1.pos.y).min(v2.pos.y).floor() as i32).max(cy0);
                    let by1 = (v0.pos.y.max(v1.pos.y).max(v2.pos.y).ceil() as i32).min(cy1 - 1);
                    if bx0 > bx1 || by0 > by1 {
                        continue;
                    }
                    let area = (v1.pos.x - v0.pos.x) * (v2.pos.y - v0.pos.y)
                        - (v2.pos.x - v0.pos.x) * (v1.pos.y - v0.pos.y);
                    if area.abs() < 1e-5 {
                        continue;
                    }
                    let inv_area = 1.0 / area;
                    let c0 = v0.color.to_array();
                    let c1 = v1.color.to_array();
                    let c2 = v2.color.to_array();
                    for py in by0..=by1 {
                        let y = py as f32 + 0.5;
                        for px in bx0..=bx1 {
                            let x = px as f32 + 0.5;
                            let w0 = ((v1.pos.x - x) * (v2.pos.y - y) - (v2.pos.x - x) * (v1.pos.y - y)) * inv_area;
                            let w1 = ((v2.pos.x - x) * (v0.pos.y - y) - (v0.pos.x - x) * (v2.pos.y - y)) * inv_area;
                            let w2 = 1.0 - w0 - w1;
                            if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                                continue;
                            }
                            let u = w0 * v0.uv.x + w1 * v1.uv.x + w2 * v2.uv.x;
                            let v = w0 * v0.uv.y + w1 * v1.uv.y + w2 * v2.uv.y;
                            let tex = sample_tex(mesh.texture_id, u, v);
                            let mut sr = [0.0f32; 4];
                            for i in 0..4 {
                                let vc = (w0 * c0[i] as f32 + w1 * c1[i] as f32 + w2 * c2[i] as f32) / 255.0;
                                sr[i] = vc * tex[i];
                            }
                            let dst = &mut fb[(py as u32 * W + px as u32) as usize];
                            let inv_a = (1.0 - sr[3]).clamp(0.0, 1.0);
                            dst[0] = ((sr[0] + (dst[0] as f32 / 255.0) * inv_a) * 255.0).round().clamp(0.0, 255.0) as u8;
                            dst[1] = ((sr[1] + (dst[1] as f32 / 255.0) * inv_a) * 255.0).round().clamp(0.0, 255.0) as u8;
                            dst[2] = ((sr[2] + (dst[2] as f32 / 255.0) * inv_a) * 255.0).round().clamp(0.0, 255.0) as u8;
                            dst[3] = 255;
                        }
                    }
                }
            }
            let raw: Vec<u8> = fb.into_iter().flat_map(|p| p).collect();
            image::RgbaImage::from_raw(W, H, raw)
                .expect("valid buffer")
                .save(out_file)
                .expect("saved QA PNG");
        };

        render_scene(&out_dir.join("hud_editor_power_label.png"), true, 0.0, Some(EditorWidget::PowerLabel));
        render_scene(&out_dir.join("hud_tab_colors_and_presets.png"), false, -450.0, None);
    }
}
