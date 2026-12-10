//! Stick reach, deadzones and trigger ranges for the virtual controller. All
//! deadzone shapes work on the stick as -1..=1 per axis (see [`axis`]) and
//! report a centered stick as 128.

use crate::profile::{BezierPoints, CurveDeadzone, CurveKind, DeadzoneShape, StickDeadzone, StickReach};

/// Apply a deadzone to one stick's raw bytes.
pub fn stick(dz: &StickDeadzone, x: u8, y: u8) -> (u8, u8) {
    let (x, y) = reach(&dz.reach, x, y);
    // Radial and axial: `size` percent of full deflection reads centered,
    // and anything past it passes through untouched.
    let size = dz.size.min(100) as f32 / 100.0;
    match dz.shape {
        DeadzoneShape::None => (x, y),
        DeadzoneShape::Radial => {
            if axis(x).hypot(axis(y)) <= size {
                (128, 128)
            } else {
                (x, y)
            }
        }
        DeadzoneShape::Axial => {
            let one = |v: u8| if axis(v).abs() <= size { 128 } else { v };
            (one(x), one(y))
        }
        DeadzoneShape::Curve => curve(dz, x, y),
    }
}

/// Stick byte to -1..=1 (0 and 255 are the ends; 127.5 is the middle).
pub(crate) fn axis(v: u8) -> f32 {
    (v as f32 - 127.5) / 127.5
}

/// -1..=1 back to a stick byte; 0 lands on 128.
fn byte(x: f32) -> u8 {
    (127.5 + x.clamp(-1.0, 1.0) * 127.5).round() as u8
}

/// Clockwise from up, in sectors rather than radians.
pub(crate) fn direction(x: f32, y: f32) -> f32 {
    (x.atan2(-y).rem_euclid(std::f32::consts::TAU)
        * 16.0 / std::f32::consts::TAU).rem_euclid(16.0)
}

pub(crate) fn reach_gain(reach: &StickReach, sector: f32) -> f32 {
    if !reach.enabled { return 1.0; }
    let sector = sector.rem_euclid(16.0);
    let i = sector.floor() as usize;
    let t = (1.0 - ((sector - i as f32) * std::f32::consts::PI).cos()) * 0.5;
    let gain = |i: usize| {
        let g = reach.gains[i];
        if g.is_finite() { g.clamp(50.0, 150.0) } else { 100.0 }
    };
    (gain(i) + (gain((i + 1) % 16) - gain(i)) * t) / 100.0
}

/// The square is intentional: raw corners must survive None and Radial.
pub(crate) fn reach(reach: &StickReach, x: u8, y: u8) -> (u8, u8) {
    if !reach.enabled || reach.gains.iter().all(|&g| g == 100.0) {
        return (x, y);
    }
    let (fx, fy) = (axis(x), axis(y));
    let gain = reach_gain(reach, direction(fx, fy));
    (byte(fx * gain), byte(fy * gain))
}

/// The curve's zones as 0..=1 of full deflection: `(inner, outer)`.
pub(crate) fn zones(c: &CurveDeadzone) -> (f32, f32) {
    let inner = (c.inner / 100.0).clamp(0.0, 0.9);
    (inner, (c.outer / 100.0).clamp(inner + 0.05, 1.0))
}

/// How far a stick is pushed, 0..=1 of full deflection after reach: the
/// x of the Curve deadzone's graph. For the editor's live dot.
pub(crate) fn stick_travel(dz: &StickDeadzone, x: u8, y: u8) -> f32 {
    let (x, y) = reach(&dz.reach, x, y);
    axis(x).hypot(axis(y)).min(1.0)
}

/// A cubic Bezier from (0, 0) to (1, 1) with control points `p`, as y for a
/// given x in 0..=1. The x of a Bezier is monotonic while its control
/// points stay inside 0..=1, so t is found by Newton-Raphson kept inside a
/// shrinking bracket, falling back to bisection where the slope is flat.
/// Weighty Aim (Kabosune/portable-mods) solves the same curve by bisection
/// alone; this converges in a few steps, as it runs for every input report.
pub fn bezier(p: BezierPoints, x: f32) -> f32 {
    let p = p.clamped();
    let x = if x.is_nan() { 0.0 } else { x.clamp(0.0, 1.0) };
    if x <= 0.0 || x >= 1.0 {
        return x;
    }
    // B(t) = 3(1-t)^2 t a + 3(1-t) t^2 b + t^3.
    let at = |a: f32, b: f32, t: f32| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    let slope = |a: f32, b: f32, t: f32| {
        let u = 1.0 - t;
        3.0 * u * u * a + 6.0 * u * t * (b - a) + 3.0 * t * t * (1.0 - b)
    };
    let (mut lo, mut hi, mut t) = (0.0f32, 1.0f32, x);
    for _ in 0..24 {
        let err = at(p.x1, p.x2, t) - x;
        if err.abs() < 1e-6 {
            break;
        }
        if err < 0.0 {
            lo = t;
        } else {
            hi = t;
        }
        let d = slope(p.x1, p.x2, t);
        let next = if d > 1e-6 { t - err / d } else { f32::NAN };
        t = if next > lo && next < hi { next } else { 0.5 * (lo + hi) };
    }
    at(p.y1, p.y2, t).clamp(0.0, 1.0)
}

/// How quick a Bezier curve is, as output per stick travel: at the start,
/// at the rim, and at its steepest. A vertical tangent reads as infinite.
pub fn bezier_slopes(p: BezierPoints) -> [f32; 3] {
    let p = p.clamped();
    // The tangent at an end points to the nearest control point that isn't
    // on top of it.
    let tangent = |dx: f32, dy: f32, dx2: f32, dy2: f32| {
        if dx > 1e-3 {
            dy / dx
        } else if dy > 1e-3 {
            f32::INFINITY
        } else if dx2 > 1e-3 {
            dy2 / dx2
        } else if dy2 > 1e-3 {
            f32::INFINITY
        } else {
            1.0
        }
    };
    let start = tangent(p.x1, p.y1, p.x2, p.y2);
    let end = tangent(1.0 - p.x2, 1.0 - p.y2, 1.0 - p.x1, 1.0 - p.y1);
    let steps = 200;
    let mut peak = start.max(end);
    let mut last = 0.0;
    for i in 1..=steps {
        let y = bezier(p, i as f32 / steps as f32);
        peak = peak.max((y - last) * steps as f32);
        last = y;
    }
    [start, end, peak]
}

/// See `CurveDeadzone`.
fn curve(dz: &StickDeadzone, x: u8, y: u8) -> (u8, u8) {
    let c = &dz.curve;
    let (fx, fy) = (axis(x), axis(y));
    let mag = fx.hypot(fy);
    if mag <= zones(c).0 {
        return (128, 128);
    }
    let out = curve_output(c, mag);
    let (mut ux, mut uy) = (fx / mag, fy / mag);
    if c.square_corners {
        let m = ux.abs().max(uy.abs());
        ux /= m;
        uy /= m;
    }
    (byte(ux * out), byte(uy * out))
}

/// The Curve deadzone's output for a stick `mag` of full deflection, before
/// square corners: what its graph draws.
pub(crate) fn curve_output(c: &CurveDeadzone, mag: f32) -> f32 {
    let (inner, outer) = zones(c);
    if mag <= inner {
        return 0.0;
    }
    // 0 at the inner edge, 1 at the outer edge.
    let mut t = ((mag - inner) / (outer - inner)).min(1.0);
    match c.kind {
        CurveKind::Response => {
            // An exponent from 2.5 (gentlest) through 1 to 0.4 (quickest).
            let r = c.response.clamp(-6.0, 6.0);
            let exponent = if r >= 0.0 {
                1.0 / (1.0 + r / 4.0)
            } else {
                1.0 - r / 4.0
            };
            t = t.powf(exponent);
        }
        CurveKind::Bezier => t = bezier(c.bezier, t),
    }
    let lift = (c.lift / 100.0).clamp(0.0, 0.5);
    if lift > 0.0 {
        // Anti-dead zone: output starts at `lift` just past the inner zone.
        t = lift + (1.0 - lift) * t;
    }
    t * (c.max_output / 100.0).clamp(0.0, 1.0)
}

/// Trigger range in percent of the pull, `[start, end]`: the span between
/// them is stretched over the full 0..=255, so below `start` reads 0 and
/// past `end` reads 255.
pub fn trigger(v: u8, range: [u8; 2]) -> u8 {
    if range[0] == 0 && range[1] >= 100 {
        return v;
    }
    let lo = range[0].min(99) as f32 * 2.55;
    let hi = (range[1].clamp(1, 100) as f32 * 2.55).max(lo + 1.0);
    let t = ((v as f32 - lo) / (hi - lo)).clamp(0.0, 1.0);
    (t * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::BEZIER_PRESETS;

    #[test]
    fn default_reach_preserves_controller_reports_and_usb_identity() {
        use crate::composer::Composer;
        use crate::device::{Feedback, Overrides, Toggles};
        use crate::profile::Profile;
        use crate::virt::usbip::{descriptors as d, wire};
        use ds_proto::{stream, Connection, InputState};

        let mut bytes = Vec::new();
        let mut add = |data: &[u8]| {
            bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
            bytes.extend_from_slice(data);
        };
        let mut p = Profile::default();
        let mut buf = [0u8; stream::MAX_REPORT];
        for disabled in [false, true] {
            if disabled {
                p.virtual_out.left_deadzone.reach.gains = [150.0; 16];
                p.virtual_out.right_deadzone.reach.gains = [50.0; 16];
            }
            let out = Composer::new().compose(
                &p, &InputState::default(), &Overrides::default(), &Feedback::default(),
                &Toggles::default(), false, 0.0, std::time::Instant::now(),
            );
            add(out.build(Connection::Bluetooth, &mut buf));
            add(out.build(Connection::Usb, &mut buf));
        }
        add(stream::build(&mut stream::StreamCounters::new(), &[0; stream::HAPTIC_FRAME], &mut buf));
        add(stream::build_audio(
            &mut stream::StreamCounters::new(), &[[0; stream::OPUS_FRAME]; stream::BLOCKS],
            &[[0; stream::HAPTIC_FRAME]; stream::BLOCKS], false, &mut buf,
        ));
        for (device, config, report) in [
            (&d::DEVICE[..], d::configuration(), &d::HID_REPORT_DESCRIPTOR[..]),
            (&d::x360::DEVICE[..], d::x360::configuration(), &[][..]),
            (&d::ds4::DEVICE[..], d::ds4::configuration(), d::ds4::HID_REPORT_DESCRIPTOR),
        ] {
            add(device);
            add(&config);
            add(report);
            let mut reply = Vec::new();
            wire::ret_submit(&mut reply, 1, 0, config.len() as u32, 0, None, &config);
            add(&reply);
        }
        add(&wire::op_common(wire::OP_REP_IMPORT, 0));
        add(&wire::op_common(wire::OP_REP_DEVLIST, 0));
        for id in [0x02, 0x12, 0x81, 0xA3] {
            add(&d::ds4::feature(id, None, &[0; 6]).unwrap());
        }
        // Captured from the unchanged report builders, before enabling reach.
        assert_eq!(bytes.as_slice(), include_bytes!("fixtures/reach-disabled.bin"));
    }

    #[test]
    fn neutral_reach_is_byte_exact_for_every_stick_position() {
        // Keep the pre-reach path here so a neutral feature cannot alter old profiles.
        fn previous(dz: &StickDeadzone, x: u8, y: u8) -> (u8, u8) {
            let size = dz.size.min(100) as f32 / 100.0;
            match dz.shape {
                DeadzoneShape::None => (x, y),
                DeadzoneShape::Radial => {
                    if axis(x).hypot(axis(y)) <= size { (128, 128) } else { (x, y) }
                }
                DeadzoneShape::Axial => {
                    let one = |v: u8| if axis(v).abs() <= size { 128 } else { v };
                    (one(x), one(y))
                }
                DeadzoneShape::Curve => curve(dz, x, y),
            }
        }
        for shape in [DeadzoneShape::None, DeadzoneShape::Radial, DeadzoneShape::Axial, DeadzoneShape::Curve] {
            let mut dz = StickDeadzone { shape, ..Default::default() };
            for neutral in 0..3 {
                dz.reach.enabled = neutral == 1;
                dz.reach.gains = [if neutral == 2 { 150.0 } else { 100.0 }; 16];
                for x in 0..=255 {
                    for y in 0..=255 {
                        assert_eq!(stick(&dz, x, y), previous(&dz, x, y), "{shape:?} {neutral} {x} {y}");
                    }
                }
            }
        }
    }

    #[test]
    fn reach_boosts_down_before_each_deadzone() {
        let mut dz = StickDeadzone { shape: DeadzoneShape::None, ..Default::default() };
        dz.reach.enabled = true;
        dz.reach.gains[8] = 116.0;
        assert!((axis(237) - 0.86).abs() < 0.002);
        assert!(stick(&dz, 128, 237).1 >= 254);
        for (x, y) in [(128, 0), (0, 128), (255, 128), (0, 0), (255, 0)] {
            assert_eq!(stick(&dz, x, y), (x, y));
        }
        dz.size = 95;
        dz.curve.inner = 90.0;
        for shape in [DeadzoneShape::Radial, DeadzoneShape::Axial, DeadzoneShape::Curve] {
            dz.shape = shape;
            assert!(stick(&dz, 128, 237).1 >= 254, "{shape:?}");
            dz.reach.enabled = false;
            assert_eq!(stick(&dz, 128, 237), (128, 128));
            dz.reach.enabled = true;
        }
    }

    #[test]
    fn reach_interpolation_is_smooth_and_cyclic() {
        let reach = StickReach {
            enabled: true,
            gains: std::array::from_fn(|i| 50.0 + i as f32 * 6.0),
        };
        for i in 0..16 {
            let at = i as f32;
            let expected = reach.gains[i] / 100.0;
            assert!((reach_gain(&reach, at) - expected).abs() < 0.000001);
            for eps in [-0.0001, 0.0001] {
                assert!((reach_gain(&reach, at + eps) - expected).abs() < 0.000001);
            }
            let next = reach.gains[(i + 1) % 16] / 100.0;
            assert!((reach_gain(&reach, at + 0.5) - (expected + next) * 0.5).abs() < 0.000001);
        }
        for (x, y, expected) in [(0.0, -1.0, 0.0), (1.0, 0.0, 4.0), (0.0, 1.0, 8.0), (-1.0, 0.0, 12.0)] {
            assert!((direction(x, y) - expected).abs() < 0.000001);
        }
    }

    #[test]
    fn reach_can_limit_a_direction_without_rounding_corners() {
        let mut dz = StickDeadzone { shape: DeadzoneShape::None, ..Default::default() };
        dz.reach.enabled = true;
        dz.reach.gains[8] = 75.0;
        let (_, y) = stick(&dz, 128, 255);
        assert!((axis(y) - 0.75).abs() < 0.005);
        for shape in [DeadzoneShape::None, DeadzoneShape::Radial] {
            dz.shape = shape;
            dz.reach.gains = [150.0; 16];
            for (x, y) in [(0, 0), (255, 255), (0, 255), (255, 0)] {
                assert_eq!(stick(&dz, x, y), (x, y));
            }
        }
    }

    #[test]
    fn reach_stays_finite_and_clips_each_axis_at_the_edges() {
        let mut r = StickReach { enabled: true, gains: [150.0; 16] };
        for x in 0..=255 {
            for y in 0..=255 {
                assert_eq!(reach(&r, x, y), (byte(axis(x) * 1.5), byte(axis(y) * 1.5)));
            }
        }
        for g in [f32::NAN, f32::INFINITY, -1000.0, 1000.0] {
            r.gains = [g; 16];
            for sector in 0..160 {
                assert!((0.5..=1.5).contains(&reach_gain(&r, sector as f32 / 10.0)));
            }
        }
    }

    #[test]
    fn radial() {
        let dz = StickDeadzone {
            shape: DeadzoneShape::Radial,
            size: 10,
            ..Default::default()
        };
        assert_eq!(stick(&dz, 130, 125), (128, 128));
        // 10 % of full deflection is about 12.75 counts from the middle.
        assert_eq!(stick(&dz, 140, 128), (128, 128));
        assert_eq!(stick(&dz, 141, 128), (141, 128));
        assert_eq!(stick(&dz, 200, 128), (200, 128));
    }

    #[test]
    fn axial() {
        let dz = StickDeadzone {
            shape: DeadzoneShape::Axial,
            size: 10,
            ..Default::default()
        };
        assert_eq!(stick(&dz, 130, 250), (128, 250));
        assert_eq!(stick(&dz, 20, 115), (20, 128));
    }

    #[test]
    fn curve_ends_and_corners() {
        let mut dz = StickDeadzone {
            shape: DeadzoneShape::Curve,
            ..Default::default()
        };
        assert_eq!(stick(&dz, 128, 128), (128, 128));
        assert_eq!(stick(&dz, 133, 128), (128, 128), "inside the inner zone");
        assert_eq!(stick(&dz, 255, 128), (255, 128));
        assert_eq!(stick(&dz, 0, 128).0, 0);
        // A diagonal on the rim reaches both ends with square corners...
        let (x, y) = stick(&dz, 218, 38);
        assert!(x >= 250 && y <= 5, "{x} {y}");
        // ...and stays on the circle without.
        dz.curve.square_corners = false;
        let (x, y) = stick(&dz, 218, 38);
        assert!((215..=222).contains(&x) && (33..=40).contains(&y), "{x} {y}");
        // A lift puts the first step past the inner zone well off center.
        dz.curve.lift = 20.0;
        let (x, _) = stick(&dz, 140, 128);
        assert!(x >= 150, "{x}");
    }

    #[test]
    fn response_curve_is_byte_exact_whatever_the_bezier_settings() {
        // The Curve deadzone before Bezier curves, kept so they cannot alter
        // old profiles.
        fn previous(c: &CurveDeadzone, x: u8, y: u8) -> (u8, u8) {
            let (fx, fy) = (axis(x), axis(y));
            let mag = fx.hypot(fy);
            let inner = (c.inner / 100.0).clamp(0.0, 0.9);
            let outer = (c.outer / 100.0).clamp(inner + 0.05, 1.0);
            if mag <= inner {
                return (128, 128);
            }
            let mut t = ((mag - inner) / (outer - inner)).min(1.0);
            let r = c.response.clamp(-6.0, 6.0);
            let exponent = if r >= 0.0 { 1.0 / (1.0 + r / 4.0) } else { 1.0 - r / 4.0 };
            t = t.powf(exponent);
            let lift = (c.lift / 100.0).clamp(0.0, 0.5);
            if lift > 0.0 {
                t = lift + (1.0 - lift) * t;
            }
            let out = t * (c.max_output / 100.0).clamp(0.0, 1.0);
            let (mut ux, mut uy) = (fx / mag, fy / mag);
            if c.square_corners {
                let m = ux.abs().max(uy.abs());
                ux /= m;
                uy /= m;
            }
            (byte(ux * out), byte(uy * out))
        }
        let mut dz = StickDeadzone { shape: DeadzoneShape::Curve, ..Default::default() };
        assert_eq!(dz.curve.kind, CurveKind::Response);
        for (i, (inner, outer, response, lift, square, max)) in [
            (7.0, 96.0, 0.0, 0.0, true, 100.0),
            (15.0, 85.0, -3.5, 10.0, false, 80.0),
            (0.0, 100.0, 6.0, 30.0, true, 50.0),
        ]
        .into_iter()
        .enumerate()
        {
            let c = &mut dz.curve;
            (c.inner, c.outer, c.response, c.lift, c.square_corners, c.max_output) =
                (inner, outer, response, lift, square, max);
            c.bezier = BEZIER_PRESETS[i * 3].1;
            c.custom = [BezierPoints::new(0.9, 0.1, 0.2, 0.8); 3];
            c.slot = i as u8;
            for x in 0..=255 {
                for y in 0..=255 {
                    assert_eq!(stick(&dz, x, y), previous(&dz.curve, x, y), "{i} {x} {y}");
                }
            }
        }
    }

    #[test]
    fn bezier_ends_linear_and_monotonic() {
        for (name, p) in BEZIER_PRESETS.iter().copied().chain([
            ("flat middle", BezierPoints::new(1.0, 0.0, 0.0, 1.0)),
            ("corner", BezierPoints::new(1.0, 1.0, 1.0, 1.0)),
            ("origin", BezierPoints::new(0.0, 0.0, 0.0, 0.0)),
            ("outside", BezierPoints::new(-2.0, 3.0, f32::NAN, f32::INFINITY)),
        ]) {
            assert_eq!(bezier(p, 0.0), 0.0, "{name}");
            assert_eq!(bezier(p, 1.0), 1.0, "{name}");
            assert_eq!(bezier(p, -0.5), 0.0, "{name}");
            assert_eq!(bezier(p, 2.0), 1.0, "{name}");
            assert_eq!(bezier(p, f32::NAN), 0.0, "{name}");
            let mut last = 0.0;
            for i in 0..=1000 {
                let y = bezier(p, i as f32 / 1000.0);
                assert!(y.is_finite() && y >= last - 1e-5, "{name} {i} {y} {last}");
                last = y;
            }
        }
        for i in 0..=100 {
            let x = i as f32 / 100.0;
            assert!((bezier(BezierPoints::LINEAR, x) - x).abs() < 1e-5, "{x}");
        }
    }

    #[test]
    fn bezier_presets_match_their_numbers() {
        let find = |name: &str| BEZIER_PRESETS.iter().find(|(n, _)| *n == name).unwrap().1;
        assert_eq!(find("Glide"), BezierPoints::new(0.30, 0.12, 0.70, 0.45));
        assert_eq!(find("Glide Precise"), BezierPoints::new(0.40, 0.16, 0.70, 0.40));
        assert_eq!(find("Glide Responsive"), BezierPoints::new(0.25, 0.15, 0.70, 0.60));
        assert_eq!(find("Enhanced Precision"), BezierPoints::new(0.70, 0.28, 1.00, 1.00));
        assert_eq!(find("Ease-out Cubic"), BezierPoints::new(0.08, 0.22, 0.22, 0.91));
        for (x, y) in [(0.10, 0.046), (0.25, 0.136), (0.50, 0.339), (0.75, 0.616), (0.90, 0.830)] {
            let got = bezier(find("Glide"), x);
            assert!((got - y).abs() <= 0.005, "{x}: {got} vs {y}");
        }
        // Glide Balanced: Weighty Aim's Balanced feel with a live start and
        // no spike at the edge.
        let balanced = find("Glide Balanced");
        assert_eq!(balanced, BezierPoints::new(0.20, 0.07, 0.84, 0.64));
        for (x, y) in [(0.10, 0.052), (0.30, 0.200), (0.50, 0.377), (0.70, 0.581), (0.90, 0.828)] {
            let got = bezier(balanced, x);
            assert!((got - y).abs() <= 0.005, "{x}: {got} vs {y}");
        }
        let [start, end, _] = bezier_slopes(balanced);
        assert!((start - 0.35).abs() < 1e-4 && (end - 2.25).abs() < 1e-4, "{start} {end}");
        // Clear of the editor's warnings: a dead start or a steep edge.
        assert!(start >= 0.2 && end <= 2.6 && balanced.x2 < 1.0);
        let [start, end, peak] = bezier_slopes(find("Glide"));
        assert!((start - 0.4).abs() < 1e-5 && (end - 55.0 / 30.0).abs() < 1e-5, "{start} {end}");
        assert!(peak >= end && peak < 2.0, "{peak}");
        assert_eq!(bezier_slopes(BezierPoints::LINEAR)[..2], [1.0, 1.0]);
        assert!((bezier_slopes(BezierPoints::LINEAR)[2] - 1.0).abs() < 1e-3);
        assert!((bezier_slopes(find("Enhanced Precision"))[1] - 2.4).abs() < 1e-4);
        assert!(bezier_slopes(BezierPoints::new(0.0, 0.5, 1.0, 1.0))[0].is_infinite());
        // Glide Precise starts gentler and Glide Responsive quicker.
        assert!(bezier(find("Glide Precise"), 0.5) < bezier(find("Glide"), 0.5));
        assert!(bezier(find("Glide Responsive"), 0.5) > bezier(find("Glide"), 0.5));
    }

    #[test]
    fn bezier_curve_shapes_before_lift_and_max_output() {
        let mut dz = StickDeadzone { shape: DeadzoneShape::Curve, ..Default::default() };
        dz.curve.kind = CurveKind::Bezier;
        dz.curve.bezier = BezierPoints::GLIDE;
        assert_eq!(stick(&dz, 128, 128), (128, 128));
        assert_eq!(stick(&dz, 133, 128), (128, 128), "inside the inner zone");
        assert_eq!(stick(&dz, 255, 128), (255, 128));
        assert_eq!(stick(&dz, 0, 128).0, 0);
        // Halfway between the zones the stick reads about a third.
        let half = 0.07 + (0.96 - 0.07) * 0.5;
        let x = byte(half);
        let out = axis(stick(&dz, x, 128).0);
        let t = (axis(x).hypot(axis(128)) - 0.07) / (0.96 - 0.07);
        assert!((out - bezier(BezierPoints::GLIDE, t)).abs() < 0.01, "{out}");
        dz.curve.lift = 20.0;
        dz.curve.max_output = 80.0;
        let lifted = axis(stick(&dz, x, 128).0);
        let want = (0.2 + 0.8 * bezier(BezierPoints::GLIDE, t)) * 0.8;
        assert!((lifted - want).abs() < 0.01, "{lifted} {want}");
        assert!((stick_travel(&dz, x, 128) - axis(x).hypot(axis(128))).abs() < 1e-6);
        assert!((curve_output(&dz.curve, axis(x).hypot(axis(128))) - want).abs() < 1e-6);
        assert!(stick_travel(&dz, 128, 128) < 0.01);
        assert_eq!(curve_output(&dz.curve, 0.05), 0.0);
        assert_eq!(stick_travel(&dz, 255, 255), 1.0);
    }

    #[test]
    fn trigger_ranges() {
        assert_eq!(trigger(100, [0, 100]), 100);
        assert_eq!(trigger(20, [10, 100]), 0);
        assert_eq!(trigger(240, [0, 90]), 255);
        assert_eq!(trigger(128, [0, 50]), 255);
        // Halfway through a 20..80 % range is half output.
        assert_eq!(trigger(128, [20, 80]), 128);
        // A range with its end at or before its start is a switch.
        assert_eq!(trigger(100, [50, 40]), 0);
        assert_eq!(trigger(130, [50, 40]), 255);
    }
}
