use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};

use crate::device::Device;
use crate::haptics::game::{TestSignal, TestSource};
use crate::install;
use crate::profile::*;
use crate::ui::theme::*;
use crate::ui::widgets::*;
use crate::ui::App;
use crate::virt;

#[derive(Clone)]
pub struct DriverInfo {
    hidhide: bool,
    usbip: bool,
    usbip_version: Option<[u16; 4]>,
    usbip_blocked: Option<String>,
}

fn preset_name(name: &'static str) -> &'static str {
    match name {
        "Linear" => crate::i18n::tr("Linear"),
        "Glide Precise" => crate::i18n::tr("Glide Precise"),
        "Glide" => crate::i18n::tr("Glide"),
        "Glide Balanced" => crate::i18n::tr("Glide Balanced"),
        "Glide Responsive" => crate::i18n::tr("Glide Responsive"),
        "Enhanced Precision" => crate::i18n::tr("Enhanced Precision"),
        "Ease-in Quadratic" => crate::i18n::tr("Ease-in Quadratic"),
        "Ease-in Cubic" => crate::i18n::tr("Ease-in Cubic"),
        "Ease-out Quadratic" => crate::i18n::tr("Ease-out Quadratic"),
        "Ease-out Cubic" => crate::i18n::tr("Ease-out Cubic"),
        _ => name,
    }
}

fn custom_name(slot: u8) -> String {
    crate::localized_format!("Custom {}", "Personalizado {}", "Personalizado {}", "自定义 {}", slot)
}

fn same_points(a: BezierPoints, b: BezierPoints) -> bool {
    (a.x1 - b.x1).abs() < 1e-4 && (a.y1 - b.y1).abs() < 1e-4
        && (a.x2 - b.x2).abs() < 1e-4 && (a.y2 - b.y2).abs() < 1e-4
}

/// A small heading inside one stick's settings.
fn sub_heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(text).size(12.5).strong().color(MUTED));
}

/// One list for every response curve: the Bezier presets, the custom slots,
/// and the classic exponent (`CurveKind::Response`).
fn curve_picker(ui: &mut egui::Ui, id: &str, c: &mut CurveDeadzone) {
    let selected = match c.kind {
        CurveKind::Response => crate::i18n::tr("Exponent (classic)").to_string(),
        CurveKind::Bezier if (1..=3).contains(&c.slot) => custom_name(c.slot),
        CurveKind::Bezier => BEZIER_PRESETS
            .iter()
            .find(|(_, p)| same_points(*p, c.bezier))
            .map(|(name, _)| preset_name(name).to_string())
            .unwrap_or_else(|| crate::i18n::tr("Custom").to_string()),
    };
    row(ui, crate::i18n::tr("Curve"), "", |ui| {
        egui::ComboBox::from_id_salt((id, "response-curve"))
            .width(190.0)
            .selected_text(selected)
            .show_ui(ui, |ui| {
                let bezier = c.kind == CurveKind::Bezier;
                for (i, (name, p)) in BEZIER_PRESETS.into_iter().enumerate() {
                    // Linear, then Glide, then DS4Windows' presets.
                    if i == 1 || i == 5 {
                        ui.separator();
                    }
                    if i == 5 {
                        ui.label(RichText::new("DS4Windows").size(11.5).color(FAINT));
                    }
                    if ui.selectable_label(bezier && c.slot == 0 && same_points(p, c.bezier), preset_name(name)).clicked() {
                        (c.kind, c.bezier, c.slot) = (CurveKind::Bezier, p, 0);
                    }
                }
                ui.separator();
                for slot in 1..=3u8 {
                    if ui.selectable_label(bezier && c.slot == slot, custom_name(slot)).clicked() {
                        c.kind = CurveKind::Bezier;
                        (c.slot, c.last_slot) = (slot, slot - 1);
                        c.bezier = c.custom[slot as usize - 1].clamped();
                    }
                }
                ui.separator();
                ui.selectable_value(&mut c.kind, CurveKind::Response, crate::i18n::tr("Exponent (classic)"));
            });
    });
}

/// What the game gets for each amount of stick travel: the deadzones
/// shaded, the anti-deadzone step, the max-output cap, and for a Bezier
/// curve its two control points, dragged in the same space. `live` is how
/// far the stick is pushed now.
fn curve_graph(ui: &mut egui::Ui, id: &str, c: &mut CurveDeadzone, live: Option<f32>) {
    use egui::{pos2, vec2, Align2, CornerRadius, FontId, Rect, Sense, Shape, Stroke, StrokeKind};
    let label_h = 16.0;
    let w = ui.available_width().min(260.0) - 16.0;
    let (space, _) = ui.allocate_exact_size(vec2(w + 16.0, w + label_h + 12.0), Sense::hover());
    let rect = Rect::from_min_size(pos2(space.left() + 8.0, space.top() + label_h + 4.0), vec2(w, w));
    let at = |x: f32, y: f32| pos2(rect.left() + x * rect.width(), rect.bottom() - y * rect.height());
    let (inner, outer) = virt::shape::zones(c);
    let lift = (c.lift / 100.0).clamp(0.0, 0.5);
    let max = (c.max_output / 100.0).clamp(0.0, 1.0);
    let painter = ui.painter().clone();
    painter.rect_filled(rect, R_CTRL, FIELD);
    for i in 1..4 {
        let f = i as f32 / 4.0;
        let grid = Stroke::new(1.0_f32, with_alpha(BORDER, 160));
        painter.line_segment([at(f, 0.0), at(f, 1.0)], grid);
        painter.line_segment([at(0.0, f), at(1.0, f)], grid);
    }
    let small = FontId::proportional(11.0);
    if inner > 0.0 {
        painter.rect_filled(Rect::from_two_pos(at(0.0, 0.0), at(inner, 1.0)), CornerRadius::ZERO, with_alpha(FAINT, 45));
        painter.text(pos2(rect.left(), rect.top() - 3.0), Align2::LEFT_BOTTOM, crate::i18n::tr("dead"), small.clone(), MUTED);
    }
    if outer < 1.0 {
        painter.rect_filled(Rect::from_two_pos(at(outer, 0.0), at(1.0, 1.0)), CornerRadius::ZERO, with_alpha(ACCENT, 30));
        painter.text(pos2(rect.right(), rect.top() - 3.0), Align2::RIGHT_BOTTOM, crate::i18n::tr("full"), small, MUTED);
    }
    painter.rect_stroke(rect, R_CTRL, Stroke::new(1.0_f32, BORDER), StrokeKind::Inside);
    painter.extend(Shape::dashed_line(&[at(0.0, 0.0), at(1.0, 1.0)], Stroke::new(1.0_f32, FAINT), 4.0, 4.0));
    if max < 0.999 {
        painter.extend(Shape::dashed_line(&[at(0.0, max), at(1.0, max)], Stroke::new(1.0_f32, with_alpha(WARN, 140)), 3.0, 3.0));
    }

    // The control points live between the zones, lifted and capped like
    // the curve itself.
    let to_graph = |bx: f32, by: f32| (inner + bx * (outer - inner), (lift + (1.0 - lift) * by) * max);
    let bezier = c.kind == CurveKind::Bezier;
    if bezier {
        let b = c.bezier;
        let arm = Stroke::new(1.0_f32, with_alpha(VIOLET, 170));
        let (p1, p2) = (to_graph(b.x1, b.y1), to_graph(b.x2, b.y2));
        painter.line_segment([at(inner, lift * max), at(p1.0, p1.1)], arm);
        painter.line_segment([at(outer, max), at(p2.0, p2.1)], arm);
    }
    let mut line = vec![at(0.0, 0.0), at(inner, 0.0)];
    line.extend((0..=96).map(|i| {
        let x = inner + 1e-4 + (1.0 - inner - 1e-4) * i as f32 / 96.0;
        at(x, virt::shape::curve_output(c, x))
    }));
    painter.add(Shape::line(line, Stroke::new(2.0_f32, ACCENT)));
    if let Some(m) = live {
        painter.circle_filled(at(m, virt::shape::curve_output(c, m)), 4.5, GOOD);
    }
    if !bezier {
        return;
    }
    let b = c.bezier;
    for (k, (bx, by)) in [(b.x1, b.y1), (b.x2, b.y2)].into_iter().enumerate() {
        let (gx, gy) = to_graph(bx, by);
        let handle = Rect::from_center_size(at(gx, gy), vec2(18.0, 18.0));
        let r = ui.interact(handle, ui.id().with((id, "bezier-point", k)), Sense::drag());
        if r.dragged() {
            if let Some(pos) = r.interact_pointer_pos() {
                let snap = |v: f32| if v.is_finite() { (v.clamp(0.0, 1.0) * 100.0).round() / 100.0 } else { 0.0 };
                let gx = (pos.x - rect.left()) / rect.width();
                let gy = (rect.bottom() - pos.y) / rect.height();
                let x = snap((gx - inner) / (outer - inner));
                let y = snap((gy / max.max(0.01) - lift) / (1.0 - lift));
                if k == 0 {
                    (c.bezier.x1, c.bezier.y1) = (x, y);
                } else {
                    (c.bezier.x2, c.bezier.y2) = (x, y);
                }
            }
        }
        let hot = r.hovered() || r.dragged();
        if hot {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        painter.circle(at(gx, gy), if hot { 7.0 } else { 6.0 }, VIOLET, Stroke::new(1.5_f32, TEXT));
    }
}

/// The response curve of a Smooth deadzone: picker, graph, a plain reading
/// of how it feels, and the exact points tucked away.
fn curve_editor(ui: &mut egui::Ui, id: &str, c: &mut CurveDeadzone, live: Option<f32>) {
    let note_id = egui::Id::new((id, "saved-as-custom"));
    let picked = (c.kind, c.slot, c.bezier);
    curve_picker(ui, id, c);
    if (c.kind, c.slot, c.bezier) != picked {
        ui.data_mut(|d| d.remove::<u8>(note_id));
    }
    c.bezier = c.bezier.clamped();
    if c.kind == CurveKind::Response {
        slider_row(
            ui,
            crate::i18n::tr("Exponent"),
            crate::i18n::tr("Below 0 is gentler near center, above 0 is quicker"),
            &mut c.response,
            -6.0..=6.0,
            "",
        );
    }
    let before = c.bezier;
    curve_graph(ui, id, c, live);
    muted(ui, crate::i18n::tr("Across: stick travel. Up: what the game gets."));
    if c.kind == CurveKind::Bezier {
        let [start, end, _] = virt::shape::bezier_slopes(c.bezier);
        let quick = |v: f32| if v < 10.0 { format!("{v:.2}×") } else { ">10×".to_string() };
        let start_word = if start < 0.7 {
            crate::i18n::tr("Gentle start")
        } else if start <= 1.3 {
            crate::i18n::tr("Even start")
        } else {
            crate::i18n::tr("Quick start")
        };
        let end_word = if end < 0.7 {
            crate::i18n::tr("soft edge")
        } else if end <= 1.3 {
            crate::i18n::tr("even edge")
        } else {
            crate::i18n::tr("quick edge")
        };
        ui.label(RichText::new(format!("{start_word} ({}) → {end_word} ({})", quick(start), quick(end))).color(TEXT));
        if start < 0.2 {
            note(ui, crate::i18n::tr("The first part of travel will feel dead"), WARN);
        }
        if end > 2.6 || c.bezier.x2 >= 1.0 {
            note(ui, crate::i18n::tr("Very steep at the edge: small shakes become big turns"), WARN);
        }
        egui::CollapsingHeader::new(crate::i18n::tr("Fine-tune points"))
            .id_salt((id, "fine-tune"))
            .default_open(false)
            .show(ui, |ui| {
                let field = |ui: &mut egui::Ui, v: &mut f32| {
                    ui.add(egui::DragValue::new(v).range(0.0..=1.0).speed(0.01).fixed_decimals(2));
                };
                for (label, x, y) in [
                    (crate::i18n::tr("Point 1"), &mut c.bezier.x1, &mut c.bezier.y1),
                    (crate::i18n::tr("Point 2"), &mut c.bezier.x2, &mut c.bezier.y2),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(label).color(MUTED));
                        ui.label("x");
                        field(ui, x);
                        ui.label("y");
                        field(ui, y);
                    });
                }
            });
        c.bezier = c.bezier.clamped();
        if !same_points(c.bezier, before) {
            // Like Weighty Aim: editing a preset turns it into the last
            // custom slot picked.
            if !(1..=3).contains(&c.slot) {
                c.slot = c.last_slot.min(2) + 1;
                ui.data_mut(|d| d.insert_temp(note_id, c.slot));
            }
            c.last_slot = c.slot - 1;
            c.custom[c.slot as usize - 1] = c.bezier;
        }
        if let Some(slot) = ui.data(|d| d.get_temp::<u8>(note_id)) {
            if slot == c.slot {
                muted(ui, &crate::localized_format!("Saved as Custom {}", "Salvo como Personalizado {}", "Guardado como Personalizado {}", "已保存为自定义 {}", slot));
            }
        }
    }
}

fn deadzone_editor(ui: &mut egui::Ui, id: &str, dz: &mut StickDeadzone, live: Option<(u8, u8)>) {
    let name = |s: DeadzoneShape| match s {
        DeadzoneShape::None => crate::i18n::tr("Off"),
        DeadzoneShape::Radial => crate::i18n::tr("Simple circle"),
        DeadzoneShape::Axial => crate::i18n::tr("Simple per axis"),
        DeadzoneShape::Curve => crate::i18n::tr("Smooth"),
    };
    let hint = match dz.shape {
        DeadzoneShape::None => "",
        DeadzoneShape::Radial | DeadzoneShape::Axial => {
            crate::i18n::tr("Cuts the center; output jumps where the deadzone ends.")
        }
        DeadzoneShape::Curve => {
            crate::i18n::tr("Rescales the rest of the travel so output starts at 0. Needed for response curves.")
        }
    };
    row(ui, crate::i18n::tr("Deadzone"), hint, |ui| {
        egui::ComboBox::from_id_salt((id, "shape"))
            .width(150.0)
            .selected_text(name(dz.shape))
            .show_ui(ui, |ui| {
                for s in [DeadzoneShape::None, DeadzoneShape::Radial, DeadzoneShape::Axial, DeadzoneShape::Curve] {
                    ui.selectable_value(&mut dz.shape, s, name(s));
                }
            });
    });
    let travel = live.map(|(x, y)| virt::shape::stick_travel(dz, x, y));
    match dz.shape {
        DeadzoneShape::Radial | DeadzoneShape::Axial => {
            slider_row(ui, crate::i18n::tr("Size"), crate::i18n::tr("Of full deflection"), &mut dz.size, 0..=60, "%");
        }
        DeadzoneShape::Curve => {
            let c = &mut dz.curve;
            slider_row(ui, crate::i18n::tr("Inner deadzone"), crate::i18n::tr("Reads centered inside this"), &mut c.inner, 0.0..=40.0, "%");
            slider_row(ui, crate::i18n::tr("Outer deadzone"), crate::i18n::tr("Reads full past this"), &mut c.outer, 50.0..=100.0, "%");
            slider_row(
                ui,
                crate::i18n::tr("Anti-deadzone"),
                crate::i18n::tr("Starts output just past the inner deadzone, for games with their own deadzone"),
                &mut c.lift,
                0.0..=30.0,
                "%",
            );
        }
        DeadzoneShape::None => {}
    }

    sub_heading(ui, crate::i18n::tr("Response curve"));
    if dz.shape != DeadzoneShape::Curve {
        ui.horizontal(|ui| {
            muted(ui, crate::i18n::tr("Response curves need the Smooth deadzone."));
            if button(ui, crate::i18n::tr("Use Smooth")).clicked() {
                dz.shape = DeadzoneShape::Curve;
            }
        });
        return;
    }
    curve_editor(ui, id, &mut dz.curve, travel);

    sub_heading(ui, crate::i18n::tr("Output"));
    let c = &mut dz.curve;
    toggle_row(
        ui,
        crate::i18n::tr("Square corners"),
        crate::i18n::tr("Reach full X and Y in the corners"),
        &mut c.square_corners,
    );
    slider_row(ui, crate::i18n::tr("Max output"), "", &mut c.max_output, 50.0..=100.0, "%");
}

fn range_row(ui: &mut egui::Ui, label: &str, r: &mut [u8; 2]) {
    row(
        ui,
        label,
        crate::i18n::tr("Below the start reads 0, past the end reads full"),
        |ui| {
            ui.add(egui::DragValue::new(&mut r[0]).range(0..=98).suffix("%"));
            ui.label(RichText::new(crate::i18n::tr("to")).color(MUTED));
            ui.add(egui::DragValue::new(&mut r[1]).range(1..=100).suffix("%"));
            if r[1] <= r[0] {
                r[1] = (r[0] + 1).min(100);
            }
        },
    );
}

/// One driver: state, name, what it's for, and an Install button (with the
/// install's progress) when it's missing.
fn driver_row(
    ui: &mut egui::Ui,
    (state, color): (&str, egui::Color32),
    name: &str,
    what: &str,
    install: Option<install::Package>,
) {
    ui.horizontal(|ui| {
        pill(ui, state, color);
        ui.label(RichText::new(name).strong());
        muted(ui, what);
    });
    let Some(pkg) = install else { return };
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        let busy = matches!(
            install::status(pkg),
            Some(
                install::Status::Downloading
                    | install::Status::Verifying
                    | install::Status::Installing
            )
        );
        if !busy && primary_button(ui, &crate::localized_format!("Install {}", "Instalar {}", "Instalar {}", "安装 {}", pkg.name())).clicked() {
            let ctx = ui.ctx().clone();
            install::start(pkg, move || ctx.request_repaint());
        }
        match install::status(pkg) {
            Some(install::Status::Downloading) => {
                ui.spinner();
                muted(ui, crate::i18n::tr("Downloading from GitHub…"));
            }
            Some(install::Status::Verifying) => {
                ui.spinner();
                muted(ui, crate::i18n::tr("Checking the download…"));
            }
            Some(install::Status::Installing) => {
                ui.spinner();
                muted(ui, crate::i18n::tr("Finish the installer that opened (Windows asks for admin first)."));
            }
            Some(install::Status::Finished { ok: true }) => muted(
                ui,
                if pkg == install::Package::HidHide {
                    crate::i18n::tr("Installed. Restart Windows if the installer asked to; this page updates on its own.")
                } else {
                    crate::i18n::tr("Installed. This page updates on its own in a few seconds.")
                },
            ),
            Some(install::Status::Finished { ok: false }) => {
                note(ui, crate::i18n::tr("The installer was closed before it finished."), WARN)
            }
            Some(install::Status::Failed(e)) => note(ui, crate::i18n::tr(&e), BAD),
            None => {}
        }
    });
}

impl App {
    /// Feed a test signal through the game-audio path of `d`, unless a game
    /// is already using it or a test is running.
    pub(crate) fn start_game_test(&mut self, d: &Arc<Device>, signal: TestSignal) {
        if self.game_test.is_some() {
            return;
        }
        let len = match signal {
            TestSignal::Actuators => 3,
            TestSignal::Speaker => 4,
        };
        let src = Arc::new(TestSource::new(Duration::from_secs(len), signal));
        if d.begin_game_audio_test(src.clone()) {
            self.game_test = Some((d.id, src));
        }
    }

    /// Detach a finished test signal. Called every frame, whatever page is
    /// showing.
    pub(crate) fn finish_game_test(&mut self) {
        if let Some((id, src)) = &self.game_test {
            if src.finished() {
                if let Some(d) = self.engine.device_list().into_iter().find(|d| d.id == *id) {
                    d.end_game_audio_test(&(src.clone() as Arc<dyn crate::haptics::game::PcmSource>));
                }
                self.game_test = None;
            }
        }
    }

    fn driver_info(&mut self) -> DriverInfo {
        let stale = self
            .virt_drivers
            .as_ref()
            .map(|(t, _)| t.elapsed() > Duration::from_secs(3))
            .unwrap_or(true);
        if stale {
            let info = DriverInfo {
                hidhide: virt::hidhide::available(),
                usbip: virt::usbip::available(),
                usbip_version: virt::usbip::driver_version(),
                usbip_blocked: virt::usbip::blocked(),
            };
            let mut info = info;
            // Debug snapshots (DSZ_DEMO_MISSING) show the install buttons.
            if cfg!(debug_assertions) && std::env::var_os("DSZ_DEMO_MISSING").is_some() {
                (info.usbip, info.hidhide, info.usbip_version) = (false, false, None);
            }
            self.virt_drivers = Some((Instant::now(), info));
        }
        self.virt_drivers.as_ref().unwrap().1.clone()
    }

    pub(crate) fn page_virtual(
        &mut self,
        ui: &mut egui::Ui,
        p: &mut Profile,
        dev: Option<&Arc<Device>>,
    ) {
        page_header(
            ui,
            crate::i18n::tr("Virtual controller"),
            crate::i18n::tr("Give games an Xbox 360 or DualSense controller driven by this one, with your mappings applied, while the real controller is hidden from them."),
        );
        let drivers = self.driver_info();

        two_columns(ui, |ui, col| {
            if col == 0 {
                card(ui, crate::i18n::tr("Controller games see"), "", |ui| {
                    let vo = &mut p.virtual_out;
                    segmented(
                        ui,
                        &mut vo.kind,
                        &[
                            (VirtualKind::Off, crate::i18n::tr("Off (native)")),
                            (VirtualKind::Xbox360, "Xbox 360"),
                            (VirtualKind::DualSense, "DualSense"),
                            (VirtualKind::DualShock4, "DualShock 4"),
                        ],
                    );
                    ui.add_space(6.0);
                    if let Some(d) = dev {
                        let st = d.virt.status.lock().clone();
                        match (st.active, &st.error) {
                            (Some(k), _) => {
                                ui.horizontal(|ui| {
                                    pill(ui, &crate::localized_format!("{} connected", "{} conectado(s)", "{} conectado(s)", "{} 已连接", crate::i18n::tr(k.label())), GOOD);
                                    muted(ui, &crate::localized_format!("via {}", "via {}", "mediante {}", "通过 {}", st.backend));
                                    if let Some(slot) = st.xinput_slot {
                                        muted(ui, &crate::localized_format!("· XInput player {}", "· jogador XInput {}", "· jugador XInput {}", "· XInput 玩家 {}", slot + 1));
                                    }
                                });
                                let n = d.virt.reports.load(Ordering::Relaxed);
                                muted(ui, &crate::localized_format!("{n} reports sent", "{n} relatórios enviados", "{n} informes enviados", "已发送 {n} 个报告"));
                                if st.game_audio_open {
                                    ui.horizontal(|ui| {
                                        pill(ui, crate::i18n::tr("Game audio open"), VIOLET);
                                        muted(
                                            ui,
                                            crate::i18n::tr("haptics are coming from the game"),
                                        );
                                    });
                                }
                            }
                            (None, Some(e)) => note(ui, e, WARN),
                            (None, None) if vo.kind != VirtualKind::Off => muted(ui, crate::i18n::tr("Starting…")),
                            _ => muted(ui, crate::i18n::tr("Games see the physical controller.")),
                        }
                        if let Some((slot, hidden)) = st.parked {
                            ui.horizontal(|ui| {
                                pill(ui, crate::i18n::tr("Xbox 360 kept"), FAINT);
                                let player = slot
                                    .map(|s| crate::localized_format!("XInput player {}", "Jogador XInput {}", "Jugador XInput {}", "XInput 玩家 {}", s + 1))
                                    .unwrap_or_else(|| crate::i18n::tr("its XInput slot").into());
                                muted(
                                    ui,
                                    &crate::localized_format!(
                                        "idle, holding {player}{}; presses Xbox buttons", "ocioso, mantendo {player}{}; envia botões Xbox", "inactivo, conserva {player}{}; pulsa botones Xbox", "空闲，占用 {player}{}；用于按下 Xbox 按钮",
                                        if hidden { crate::i18n::tr(", hidden from games") } else { "" }
                                    ),
                                );
                            });
                        }
                        if st.active.is_some() {
                            if st.hidden {
                                ui.horizontal(|ui| {
                                    pill(ui, crate::i18n::tr("Real controller hidden"), ACCENT);
                                    muted(ui, "HidHide");
                                });
                                muted(ui, crate::i18n::tr("Apps that already had the controller open keep it until they restart (Steam, an open game)."));
                            } else if let Some(n) = &st.hide_note {
                                note(ui, n, WARN);
                            }
                        }
                        if let Some(exe) = self.engine.fallback_exe.read().clone() {
                            note(
                                ui,
                                &crate::localized_format!(
                                    "{exe} has no DualSense support, so games see the fallback controller from Profiles & games.", "{exe} não tem suporte a DualSense; será usado o controle alternativo de Perfis e jogos.", "{exe} no es compatible con DualSense, así que los juegos reciben el mando alternativo de Perfiles y juegos.", "{exe} 不支持 DualSense，因此游戏看到的是“配置文件与游戏”中设置的备用手柄。"
                                ),
                                VIOLET,
                            );
                        }
                    } else {
                        let idle = self.engine.pads.list();
                        if idle.is_empty() {
                            muted(ui, crate::i18n::tr("Connect a controller to start the virtual one."));
                        }
                        for pad in idle {
                            ui.horizontal(|ui| {
                                pill(ui, &crate::localized_format!("{} connected", "{} conectado(s)", "{} conectado(s)", "{} 已连接", pad.kind().label()), GOOD);
                                muted(
                                    ui,
                                    &crate::localized_format!(
                                        "via {} · waiting for your controller", "via {} · aguardando seu controle", "mediante {} · esperando tu mando", "通过 {} · 正在等待你的手柄",
                                        pad.target.backend()
                                    ),
                                );
                            });
                        }
                    }
                    ui.add_space(6.0);
                    toggle_row(
                        ui,
                        crate::i18n::tr("Hide the real controller"),
                        crate::i18n::tr("So games and Steam only see the virtual one"),
                        &mut vo.hide_physical,
                    );
                    let mut keep = self.engine.settings.read().persistent_virtual;
                    if toggle_row(
                        ui,
                        crate::i18n::tr("Stay connected while the controller is off"),
                        crate::i18n::tr("Plugged in when the app starts and kept while the controller sleeps or drops out, so games keep the same pad and XInput slot"),
                        &mut keep,
                    ) {
                        self.engine.settings.write().persistent_virtual = keep;
                        self.engine.settings_changed();
                    }
                    let mut keep_xbox = self.engine.settings.read().keep_xbox_pad;
                    if toggle_row(
                        ui,
                        crate::i18n::tr("Keep the Xbox 360 controller as player 1"),
                        crate::i18n::tr("While a DualSense or native profile is active it stays plugged in, idle and hidden from games, presses Xbox buttons, and drives Game Bar while it is open. Off: unplugged, with a helper pad for Xbox buttons"),
                        &mut keep_xbox,
                    ) {
                        self.engine.settings.write().keep_xbox_pad = keep_xbox;
                        self.engine.settings_changed();
                    }
                    let mut ctl = self.engine.settings.read().hidhide_control;
                    if toggle_row(
                        ui,
                        crate::i18n::tr("Use HidHide"),
                        crate::i18n::tr("Off: profiles never hide a controller. Every hide is undone on exit"),
                        &mut ctl,
                    ) {
                        self.engine.settings.write().hidhide_control = ctl;
                        self.engine.settings_changed();
                    }
                    if ctl && drivers.hidhide {
                        let health = self.engine.hider.health();
                        if let Some(w) = &health.warning {
                            note(ui, w, WARN);
                        }
                        if let Some((at, what)) = &health.repaired {
                            if at.elapsed() < Duration::from_secs(15 * 60) {
                                let what = what.iter().map(|w| crate::i18n::tr(w)).collect::<Vec<_>>().join("; ");
                                note(
                                    ui,
                                    &crate::localized_format!(
                                        "HidHide was changed outside DSZ, so DSZ {what}.", "O HidHide foi alterado fora do DSZ, então o DSZ {what}.", "HidHide se cambió fuera de DSZ, así que DSZ {what}.", "HidHide 在 DSZ 之外被修改过，因此 DSZ {what}。"
                                    ),
                                    ACCENT,
                                );
                            }
                        }
                        muted(ui, crate::i18n::tr("DSZ checks HidHide every few seconds and puts back what it needs if it was changed in HidHide's own window: the real controller hidden, the virtual one visible, DSZ allowed to see the controller. Other devices and apps there are left alone."));
                    }
                });
                ui.add_space(12.0);
                card(
                    ui,
                    crate::i18n::tr("Drivers on this PC"),
                    crate::i18n::tr("Two free, open-source drivers. Install either with one click: the official release is downloaded, verified, and its installer opened."),
                    |ui| {
                        let usbip_name = match drivers.usbip_version {
                            Some(v) => format!("usbip-win2 {}.{}.{}.{}", v[0], v[1], v[2], v[3]),
                            None => "usbip-win2".to_string(),
                        };
                        let usbip_state = if drivers.usbip_blocked.is_some() {
                            ("unsafe", WARN)
                        } else if drivers.usbip {
                            (crate::i18n::tr("ready"), GOOD)
                        } else {
                            (crate::i18n::tr("missing"), FAINT)
                        };
                        driver_row(
                            ui,
                            usbip_state,
                            &usbip_name,
                            crate::i18n::tr("Xbox 360, DualSense, and DualShock 4 controllers"),
                            (!drivers.usbip && drivers.usbip_blocked.is_none())
                                .then_some(install::Package::Usbip),
                        );
                        driver_row(
                            ui,
                            if drivers.hidhide { (crate::i18n::tr("ready"), GOOD) } else { (crate::i18n::tr("missing"), FAINT) },
                            "HidHide",
                            crate::i18n::tr("Hides the real controller, so games see only the virtual one"),
                            (!drivers.hidhide).then_some(install::Package::HidHide),
                        );
                        if let Some(why) = &drivers.usbip_blocked {
                            note(ui, why, WARN);
                        }
                    },
                );
            } else {
                let ds_profile = {
                    let s = self.engine.settings.read();
                    s.auto_dualsense.then(|| s.dualsense_profile.clone())
                };
                card(
                    ui,
                    crate::i18n::tr("Game feedback"),
                    crate::i18n::tr("What the game sends back to the virtual controller"),
                    |ui| {
                        let vo = &mut p.virtual_out;
                        toggle_row(
                            ui,
                            crate::i18n::tr("Rumble"),
                            crate::i18n::tr("Through the controller's rumble, or on the haptic stream while it runs"),
                            &mut vo.game_rumble,
                        );
                        toggle_row(
                            ui,
                            crate::i18n::tr("Adaptive triggers"),
                            crate::i18n::tr("DualSense mode"),
                            &mut vo.game_triggers,
                        );
                        if vo.game_triggers && vo.kind == VirtualKind::DualSense {
                            slider_row(
                                ui,
                                crate::i18n::tr("L2 effect strength"),
                                crate::i18n::tr("100% is as the game sends it; 0% turns it off"),
                                &mut vo.left_game_trigger_strength,
                                0..=100,
                                "%",
                            );
                            slider_row(
                                ui,
                                crate::i18n::tr("R2 effect strength"),
                                crate::i18n::tr("100% is as the game sends it; 0% turns it off"),
                                &mut vo.right_game_trigger_strength,
                                0..=100,
                                "%",
                            );
                        }
                        toggle_row(
                            ui,
                            crate::i18n::tr("Lightbar and LEDs"),
                            crate::i18n::tr("DualSense and DualShock 4 modes"),
                            &mut vo.game_leds,
                        );
                        if vo.kind == VirtualKind::DualSense {
                            toggle_row(
                                ui,
                                crate::i18n::tr("Game haptics"),
                                crate::i18n::tr("The game's haptic audio, to the actuators (Bluetooth or USB)"),
                                &mut vo.game_haptics,
                            );
                            if vo.game_haptics {
                                slider_row(
                                    ui,
                                    crate::i18n::tr("Haptics level"),
                                    crate::i18n::tr("Above 100% makes faint effects stronger"),
                                    &mut vo.game_haptics_level,
                                    0..=crate::haptics::streamer::LEVEL_MAX,
                                    "%",
                                );
                            }
                            toggle_row(
                                ui,
                                crate::i18n::tr("Game speaker"),
                                crate::i18n::tr("The game's controller-speaker sound, to the speaker (Bluetooth or USB)"),
                                &mut vo.game_speaker,
                            );
                            if vo.game_speaker {
                                slider_row(
                                    ui,
                                    crate::i18n::tr("Speaker level"),
                                    crate::i18n::tr("Above 100% makes quiet sounds louder"),
                                    &mut vo.game_speaker_level,
                                    0..=crate::haptics::streamer::LEVEL_MAX,
                                    "%",
                                );
                            }
                        } else if let Some(name) = &ds_profile {
                            muted(ui, &crate::localized_format!(
                                "Game haptics and speaker sound need a virtual DualSense. Games with DualSense support switch to the \"{name}\" profile, so set them there.",
                                "A háptica e o som do alto-falante do jogo precisam de um DualSense virtual. Jogos com suporte ao DualSense mudam para o perfil \"{name}\"; ajuste-os lá.",
                                "La háptica y el sonido del altavoz del juego necesitan un DualSense virtual. Los juegos compatibles con DualSense cambian al perfil \"{name}\"; ajústalos allí.", "游戏触觉和扬声器声音需要虚拟 DualSense。支持 DualSense 的游戏会切换到“{name}”配置文件，请在那里设置。"
                            ));
                        } else {
                            muted(ui, crate::i18n::tr("Game haptics and speaker sound need a virtual DualSense."));
                        }
                        if let Some(d) = dev {
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(crate::i18n::tr("Game speaker sound")).color(MUTED));
                                meter(
                                    ui,
                                    d.speaker_level.load(Ordering::Relaxed) as f32 / 255.0,
                                    VIOLET,
                                    184.0,
                                );
                            });
                            let fb = d.feedback.lock();
                            let g = fb.game.clone();
                            let (h, l) = fb.game_rumble_now();
                            drop(fb);
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(crate::i18n::tr("Game rumble")).color(MUTED));
                                meter(ui, h as f32 / 255.0, ACCENT, 90.0);
                                meter(ui, l as f32 / 255.0, VIOLET, 90.0);
                            });
                            if g.reports > 0 {
                                muted(ui, &crate::localized_format!("{} output report(s) from the game", "{} relatório(s) de saída do jogo", "{} informe(s) de salida del juego", "来自游戏的 {} 个输出报告", g.reports));
                            }
                            ui.add_space(6.0);
                            let testing = self.game_test.is_some();
                            let label = if testing { crate::i18n::tr("Testing…") } else { crate::i18n::tr("Test game haptics") };
                            // On a cable the game-haptics path plays only for a
                            // virtual DualSense (haptics::usb::wanted).
                            let playable = d.is_bluetooth() || vo.kind == VirtualKind::DualSense;
                            if ui.add_enabled_ui(playable, |ui| button(ui, label).clicked()).inner {
                                self.start_game_test(d, TestSignal::Actuators);
                            }
                            if playable {
                                muted(ui, crate::i18n::tr("Plays a sweep on the left grip, then the right, through the game-haptics path."));
                            } else {
                                muted(ui, crate::i18n::tr("Over USB, game haptics need a virtual DualSense. Games with their own DualSense support play them directly."));
                            }
                            if !testing && d.virt.status.lock().game_audio_open {
                                muted(ui, crate::i18n::tr("A game is using the virtual DualSense; its haptics play here."));
                            }
                        }
                    },
                );
                ui.add_space(12.0);
                card(
                    ui,
                    crate::i18n::tr("Sticks and triggers"),
                    crate::i18n::tr("Applied to what the game sees"),
                    |ui| {
                        let vo = &mut p.virtual_out;
                        let mut sticks = dev.map(|d| {
                            let i = d.snapshot().input;
                            [(i.lx, i.ly), (i.rx, i.ry)]
                        });
                        // Debug snapshots (DSZ_DEMO) show the sticks off center.
                        if cfg!(debug_assertions) && std::env::var_os("DSZ_DEMO").is_some() {
                            sticks = Some([(60, 90), (214, 92)]);
                        }
                        ui.label(RichText::new(crate::i18n::tr("Left stick")).strong());
                        deadzone_editor(ui, "dz-left", &mut vo.left_deadzone, sticks.map(|s| s[0]));
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut vo.invert[0], crate::i18n::tr("Invert X"));
                            ui.checkbox(&mut vo.invert[1], crate::i18n::tr("Invert Y"));
                        });
                        ui.add_space(6.0);
                        ui.label(RichText::new(crate::i18n::tr("Right stick")).strong());
                        deadzone_editor(ui, "dz-right", &mut vo.right_deadzone, sticks.map(|s| s[1]));
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut vo.invert[2], crate::i18n::tr("Invert X"));
                            ui.checkbox(&mut vo.invert[3], crate::i18n::tr("Invert Y"));
                        });
                        ui.add_space(6.0);
                        range_row(ui, crate::i18n::tr("L2 range"), &mut vo.left_trigger_range);
                        range_row(ui, crate::i18n::tr("R2 range"), &mut vo.right_trigger_range);
                        toggle_row(
                        ui,
                        crate::i18n::tr("Touchpad passthrough"),
                        crate::i18n::tr("Keep sending touches to a virtual DualSense while the touchpad drives the mouse"),
                        &mut vo.touch_passthrough,
                    );
                        muted(
                            ui,
                            crate::i18n::tr("Sticks set to mouse, scroll, or keys read centered in the game."),
                        );
                    },
                );
            }
        });
    }
}
