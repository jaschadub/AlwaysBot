//! Windows reports physical desktop pixels. The pet moves in logical
//! pixels relative to the primary monitor.
use super::{Desk, Rect, Sighting, Window, X11Screen, SOLID_TITLES};
use alwaysbot_layer::windows::{self, Frame};

pub(super) struct Desktop(pub X11Screen);

impl Desktop {
    fn point(&self, x: i32, y: i32) -> (f64, f64) {
        let s = self.0;
        (
            (f64::from(x) - s.x) / s.scale,
            (f64::from(y) - s.y) / s.scale,
        )
    }

    fn sighting(&self, frames: Vec<Frame>, work_bottom: Option<i32>) -> Sighting {
        let s = self.0;
        let floor_margin = work_bottom
            .map(|bottom| self.point(0, bottom).1)
            .filter(|&y| y > 0.0 && y <= s.height)
            .map_or(s.floor_margin, |y| s.height - y);
        // EnumWindows starts at the front. Scene::ledges expects the
        // opposite order so covered parts of a window cannot catch the pet.
        let mut windows = Vec::new();
        for frame in frames.into_iter().rev() {
            if frame
                .own_title
                .as_deref()
                .is_some_and(|title| !SOLID_TITLES.contains(&title))
            {
                continue;
            }
            let (x, y) = self.point(frame.left, frame.top);
            let (right, bottom) = self.point(frame.right, frame.bottom);
            if x >= s.width
                || y >= s.height
                || right <= 0.0
                || bottom <= 0.0
                || right <= x
                || bottom <= y
            {
                continue;
            }
            // Keep the real origin even when a window straddles monitors.
            // The pet uses the change in x to ride a moving window.
            windows.push(Window {
                id: frame.id,
                rect: Rect::new(x, y, right - x, bottom - y),
            });
        }
        Sighting {
            windows,
            floor_margin,
            ..Sighting::default()
        }
    }
}

impl Desk for Desktop {
    fn name(&self) -> &'static str {
        "Windows"
    }

    fn look(&mut self) -> Option<Sighting> {
        Some(self.sighting(windows::frames(), windows::work_bottom()))
    }

    fn pointer(&mut self) -> Option<(f64, f64)> {
        windows::pointer().map(|(x, y)| self.point(x, y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alwaysbot_core::roam::{Mind, Pet, Scene, Size};

    fn desktop() -> Desktop {
        Desktop(X11Screen {
            x: 0.0,
            y: 0.0,
            width: 1280.0,
            height: 720.0,
            scale: 1.5,
            floor_margin: 48.0,
        })
    }

    fn scene(frames: Vec<Frame>, bottom: Option<i32>) -> Scene {
        let desktop = desktop();
        let found = desktop.sighting(frames, bottom);
        Scene {
            width: desktop.0.width,
            height: desktop.0.height,
            windows: found.windows,
            floor_margin: found.floor_margin,
            sees_windows: true,
            fullscreen: false,
        }
    }

    fn frame(id: u64, left: i32, top: i32, right: i32, title: Option<&str>) -> Frame {
        Frame {
            id,
            left,
            top,
            right,
            bottom: 950,
            own_title: title.map(str::to_owned),
        }
    }

    fn settle(pet: &mut Pet, scene: &Scene) -> (i32, i32) {
        for _ in 0..180 {
            pet.step(scene, Mind::Attending);
        }
        let view = pet.view();
        (view.x, view.y)
    }

    #[test]
    fn starts_and_lands_above_the_taskbar_even_when_released_below_it() {
        let initial = scene(vec![], None);
        let mut pet = Pet::new(&initial, 1);
        assert_eq!(settle(&mut pet, &initial).1, 672);
        pet.grab_by(500.0, 710.0, (0.0, 0.0));
        pet.drop_down();
        assert_eq!(settle(&mut pet, &scene(vec![], Some(990))), (500, 660));
        assert_eq!(settle(&mut pet, &scene(vec![], Some(1080))).1, 720);
    }

    #[test]
    fn a_drop_lands_on_a_visible_frame_and_rides_it_until_it_disappears() {
        let initial = scene(vec![frame(3, 300, 600, 1200, None)], Some(1008));
        let mut pet = Pet::new(&initial, 2);
        pet.grab_by(420.0, 280.0, (0.0, 0.0));
        pet.drop_down();
        assert_eq!(settle(&mut pet, &initial), (420, 400));
        let moved = scene(vec![frame(3, 330, 540, 1230, None)], Some(1008));
        assert_eq!(settle(&mut pet, &moved), (440, 360));
        assert_eq!(settle(&mut pet, &scene(vec![], None)), (440, 672));
    }

    #[test]
    fn only_exposed_edges_count_and_the_pet_cannot_stand_on_itself() {
        let scene = scene(
            vec![
                frame(1, 0, 200, 1920, Some("Buddy")),
                frame(2, 600, 300, 900, Some("AlwaysBot settings")),
                frame(3, -300, 600, 1500, None),
                frame(4, 1920, 400, 2200, None),
            ],
            None,
        );
        assert_eq!(scene.windows.len(), 2);
        let spans: Vec<_> = scene
            .ledges(Size::ROBOT)
            .into_iter()
            .filter(|l| l.window == Some(3))
            .map(|l| (l.from, l.to))
            .collect();
        assert_eq!(spans, [(0.0, 400.0), (600.0, 1000.0)]);
    }
}
