//! The icon in the tray, with the mark of what the workflow does: the marks of the app's own lists
//! ([`segal_cpui::ItemMark`]), as few pixels as a tray has can show them.
//!
//! The shape says the state and the color repeats it. The mark stands in the lower right corner on
//! the ground of the icon, so that it reads the same on a light and on a dark taskbar.

use std::sync::OnceLock;

use astarot_platform::{TrayPicture, TrayState};

/// The app's icon in the sizes of a tray, each drawn for its size.
const ICONS: [&[u8]; 5] = [
    include_bytes!("../../../docs/brand/astarot/icon-16.png"),
    include_bytes!("../../../docs/brand/astarot/icon-24.png"),
    include_bytes!("../../../docs/brand/astarot/icon-32.png"),
    include_bytes!("../../../docs/brand/astarot/icon-48.png"),
    include_bytes!("../../../docs/brand/astarot/icon-64.png"),
];

type Rgb = [f32; 3];

const fn rgb(hex: u32) -> Rgb {
    [(hex >> 16 & 0xff) as f32, (hex >> 8 & 0xff) as f32, (hex & 0xff) as f32]
}

/// The ground of the icon.
const GROUND: Rgb = rgb(0x24_1432);
/// The green of a running item. The other two are stronger than in the app, where a mark has more
/// room and words beside it.
const GREEN: Rgb = rgb(0x34_d399);
const AMBER: Rgb = rgb(0xf5_b13d);
const RED: Rgb = rgb(0xf0_5252);
const WHITE: Rgb = rgb(0xff_ffff);

/// The icon with the mark of `state`, in every size there is of it.
pub fn tray_pictures(state: TrayState) -> Vec<TrayPicture> {
    static PLAIN: OnceLock<Vec<TrayPicture>> = OnceLock::new();
    let plain = PLAIN.get_or_init(|| {
        let read = |png| image::load_from_memory_with_format(png, image::ImageFormat::Png).ok();
        ICONS.into_iter().filter_map(read).map(|icon| TrayPicture { size: icon.width(), rgba: icon.into_rgba8().into_raw() }).collect()
    });
    plain.iter().map(|icon| {
        let mut icon = icon.clone();
        mark(&mut icon, state);
        icon
    }).collect()
}

/// How far `at` is from the line between two points.
fn from_line(at: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (along, to) = ((b.0 - a.0, b.1 - a.1), (at.0 - a.0, at.1 - a.1));
    let length = along.0 * along.0 + along.1 * along.1;
    let t = if length == 0. { 0. } else { ((to.0 * along.0 + to.1 * along.1) / length).clamp(0., 1.) };
    (to.0 - along.0 * t).hypot(to.1 - along.1 * t)
}

fn mark(icon: &mut TrayPicture, state: TrayState) {
    let n = icon.size as f32;
    // What has a sign in it needs more room than a dot.
    let (color, sign, radius) = match state {
        TrayState::Off => return,
        TrayState::Idle => (AMBER, None, n * 0.25),
        TrayState::Starting => (GREEN, None, n * 0.25),
        TrayState::Running => (GREEN, None, n * 0.23),
        TrayState::Attention => (AMBER, Some(GROUND), n * 0.31),
        TrayState::Failed => (RED, Some(WHITE), n * 0.31),
    };
    let ring = matches!(state, TrayState::Idle | TrayState::Starting).then_some((n * 0.1).max(1.7));
    let edge = (n * 0.06).max(1.);
    let center = (n - radius, n - radius);
    for y in 0..icon.size {
        for x in 0..icon.size {
            let at = (x as f32 + 0.5, y as f32 + 0.5);
            let from_center = (at.0 - center.0).hypot(at.1 - center.1);
            let pixel = &mut icon.rgba[((y * icon.size + x) * 4) as usize..][..4];
            // How much of the pixel is inside, by how far its middle is from the edge.
            let mut lay = |inside: f32, color: Rgb| over(pixel, color, (inside + 0.5).clamp(0., 1.));
            lay(radius + edge - from_center, GROUND);
            match ring {
                // Open at the top right while it starts, as the spinner in the app.
                Some(_) if state == TrayState::Starting && at.0 > center.0 && at.1 < center.1 => (),
                Some(width) => lay(width / 2. - (from_center - (radius - width / 2.)).abs(), color),
                None => lay(radius - from_center, color),
            }
            let Some(sign) = sign else { continue };
            let point = |x: f32, y: f32| (center.0 + x * radius, center.1 + y * radius);
            let bar = (radius * 0.17).max(0.75);
            let from_sign = if state == TrayState::Failed {
                let reach = 0.4;
                from_line(at, point(-reach, -reach), point(reach, reach)).min(from_line(at, point(-reach, reach), point(reach, -reach)))
            } else {
                from_line(at, point(0., -0.5), point(0., 0.08)).min(from_line(at, point(0., 0.55), point(0., 0.55)))
            };
            lay(bar - from_sign, sign);
        }
    }
}

/// Lays `color` over a pixel, `strength` of it.
fn over(pixel: &mut [u8], color: Rgb, strength: f32) {
    if strength == 0. {
        return;
    }
    let under = f32::from(pixel[3]) / 255. * (1. - strength);
    let opaque = strength + under;
    for (channel, color) in pixel.iter_mut().zip(color) {
        *channel = ((color * strength + f32::from(*channel) * under) / opaque).round() as u8;
    }
    pixel[3] = (opaque * 255.).round() as u8;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(icon: &TrayPicture, x: u32, y: u32) -> [u8; 4] {
        icon.rgba[((y * icon.size + x) * 4) as usize..][..4].try_into().unwrap()
    }

    #[test]
    fn each_state_has_a_picture_of_its_own_in_every_size() {
        let drawn = TrayState::ALL.map(tray_pictures);
        for pictures in &drawn {
            assert_eq!(pictures.iter().map(|icon| icon.size).collect::<Vec<_>>(), [16, 24, 32, 48, 64]);
            assert!(pictures.iter().all(|icon| icon.rgba.len() == (icon.size * icon.size * 4) as usize));
        }
        for size in 0..ICONS.len() {
            let unique: std::collections::HashSet<_> = drawn.iter().map(|pictures| &pictures[size].rgba).collect();
            assert_eq!(unique.len(), TrayState::ALL.len(), "size {size}");
        }
    }

    #[test]
    fn the_mark_stays_in_its_corner_and_nothing_is_marked_while_all_is_off() {
        let off = tray_pictures(TrayState::Off);
        let icon = image::load_from_memory(ICONS[2]).unwrap().into_rgba8();
        assert_eq!(off[2].rgba, icon.into_raw());
        for state in TrayState::ALL {
            for (plain, marked) in off.iter().zip(tray_pictures(state)) {
                for (x, y) in (0..plain.size).flat_map(|y| (0..plain.size).map(move |x| (x, y))) {
                    // The mark never reaches the first quarter of a side.
                    if x < plain.size / 4 || y < plain.size / 4 {
                        assert_eq!(pixel(plain, x, y), pixel(&marked, x, y), "{state:?} {x},{y}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_state_reads_without_its_color() {
        let bright = |state, x: f32, y: f32| {
            let icon = &tray_pictures(state)[4];
            let [r, g, b, a] = pixel(icon, (x * 64.) as u32, (y * 64.) as u32);
            assert_eq!(a, 255, "the ground is behind it");
            (u32::from(r) + u32::from(g) + u32::from(b)) / 3
        };
        // The middle of the mark is filled while it runs, and hollow while it starts or waits.
        assert!(bright(TrayState::Running, 0.77, 0.77) > 100);
        for hollow in [TrayState::Starting, TrayState::Idle] {
            assert!(bright(hollow, 0.75, 0.75) < 60, "{hollow:?}");
        }
        // The ring is open while it starts, and closed while it waits.
        assert!(bright(TrayState::Starting, 0.89, 0.61) < 60);
        assert!(bright(TrayState::Idle, 0.89, 0.61) > 100);
        // One sign is dark on the mark, the other light.
        assert!(bright(TrayState::Attention, 0.69, 0.62) < 60);
        assert!(bright(TrayState::Failed, 0.69, 0.69) > 200);
    }
}
