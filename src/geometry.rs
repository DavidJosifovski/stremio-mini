//! Pure window maths, kept free of Win32 calls so it can be unit tested.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

pub const ASPECTS: [(i32, i32, &str); 3] = [(16, 9, "16:9"), (239, 100, "2.39"), (4, 3, "4:3")];

impl Rect {
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn covers(&self, o: &Rect) -> bool {
        self.x <= o.x && self.y <= o.y && self.right() >= o.right() && self.bottom() >= o.bottom()
    }
}

/// Largest allowed size for the wanted width that still fits the work area.
pub fn size_for(width: i32, aspect: usize, min_w: i32, work: &Rect) -> (i32, i32) {
    let (aw, ah, _) = ASPECTS[aspect % ASPECTS.len()];
    let max_w = work.w.min(work.h * aw / ah).max(1);
    let w = width.clamp(min_w.min(max_w), max_w);
    (w, (w * ah + aw / 2) / aw)
}

/// Push the rectangle fully inside the work area.
pub fn keep_inside(r: Rect, work: &Rect) -> Rect {
    Rect {
        x: r.x.min(work.right() - r.w).max(work.x),
        y: r.y.min(work.bottom() - r.h).max(work.y),
        ..r
    }
}

/// Stick to work-area edges that are closer than `dist`.
pub fn snap(mut r: Rect, work: &Rect, dist: i32) -> Rect {
    if (r.x - work.x).abs() < dist {
        r.x = work.x;
    } else if (r.right() - work.right()).abs() < dist {
        r.x = work.right() - r.w;
    }
    if (r.y - work.y).abs() < dist {
        r.y = work.y;
    } else if (r.bottom() - work.bottom()).abs() < dist {
        r.y = work.bottom() - r.h;
    }
    r
}

/// Resize while holding still whichever corner is nearest a screen corner.
pub fn resize_anchored(r: Rect, width: i32, aspect: usize, min_w: i32, work: &Rect) -> Rect {
    let (w, h) = size_for(width, aspect, min_w, work);
    let keep_right = r.x + r.w / 2 > work.x + work.w / 2;
    let keep_bottom = r.y + r.h / 2 > work.y + work.h / 2;
    let x = if keep_right { r.right() - w } else { r.x };
    let y = if keep_bottom { r.bottom() - h } else { r.y };
    keep_inside(Rect { x, y, w, h }, work)
}

#[cfg(test)]
mod tests {
    use super::*;
    const WORK: Rect = Rect {
        x: 0,
        y: 0,
        w: 1920,
        h: 1040,
    };

    #[test]
    fn size_keeps_aspect_and_limits() {
        assert_eq!(size_for(480, 0, 240, &WORK), (480, 270));
        assert_eq!(size_for(10, 0, 240, &WORK), (240, 135));
        let (w, h) = size_for(9999, 0, 240, &WORK);
        assert!(w <= 1920 && h <= 1040);
    }

    #[test]
    fn resize_holds_bottom_right_corner() {
        let r = Rect {
            x: 1424,
            y: 754,
            w: 480,
            h: 270,
        };
        let n = resize_anchored(r, 640, 0, 240, &WORK);
        assert_eq!((n.right(), n.bottom()), (r.right(), r.bottom()));
        assert_eq!((n.w, n.h), (640, 360));
    }

    #[test]
    fn snapping_and_bounds() {
        let r = Rect {
            x: 8,
            y: 765,
            w: 480,
            h: 270,
        };
        let s = snap(r, &WORK, 16);
        assert_eq!((s.x, s.bottom()), (0, 1040));
        let off = Rect {
            x: 5000,
            y: -400,
            w: 480,
            h: 270,
        };
        assert!(WORK.covers(&keep_inside(off, &WORK)));
    }

    #[test]
    fn works_on_monitor_left_of_primary() {
        let work = Rect {
            x: -2560,
            y: 100,
            w: 2560,
            h: 1400,
        };
        let r = keep_inside(
            Rect {
                x: -9000,
                y: 0,
                w: 480,
                h: 270,
            },
            &work,
        );
        assert_eq!((r.x, r.y), (-2560, 100));
    }
}
