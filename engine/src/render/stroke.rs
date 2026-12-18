//! [eng] One-pixel strokes. Distribute coverage between the two nearest
//! pixel centres (Wu), batching by opacity for SDL's software and GPU paths.
use super::*;

const LEVELS: usize = 16;

thread_local! {
    /// Point bins kept between calls (strokes are drawn by the hundred per frame).
    static BINS: std::cell::RefCell<[Vec<FPoint>; LEVELS]> = std::cell::RefCell::new(Default::default());
}

pub fn stroke<T: RenderTarget>(canvas: &mut Canvas<T>, points: &[FPoint]) -> Result<()> {
    BINS.with_borrow_mut(|bins| {
        bins.iter_mut().for_each(Vec::clear);
        stroke_into(canvas, points, bins)
    })
}

fn stroke_into<T: RenderTarget>(canvas: &mut Canvas<T>, points: &[FPoint], bins: &mut [Vec<FPoint>; LEVELS]) -> Result<()> {
    let (w, h) = canvas.output_size()?;
    let closed = points.first() == points.last();
    for (index, edge) in points.windows(2).enumerate() {
        let (a, b) = (edge[0], edge[1]);
        let steep = (b.y - a.y).abs() > (b.x - a.x).abs();
        let axes = |p: FPoint| if steep { (p.y, p.x) } else { (p.x, p.y) };
        let ((x, y), (end, v)) = (axes(a), axes(b));
        let (limit, other) = if steep { (h, w) } else { (w, h) };
        if x == end {
            continue;
        }
        let slope = (v - y) / (end - x);
        // Each edge owns its start in strip order. Sorting the endpoints before
        // excluding one would double-paint minima and leave holes at maxima.
        let last = !closed && index + 2 == points.len();
        let (lo, hi) = if x < end {
            (x.round(), end.round() + u8::from(last) as f32)
        } else {
            (end.round() + u8::from(!last) as f32, x.round() + 1.)
        };
        for i in (lo as i32).max(0)..(hi as i32).min(limit as i32) {
            let j = y + slope * (i as f32 - x);
            if j < -1. || j >= other as f32 {
                continue;
            }
            let low = j.floor();
            let k = ((j - low) * LEVELS as f32).round() as usize;
            for (row, alpha) in [(low, LEVELS - k), (low + 1., k)] {
                if alpha > 0 {
                    bins[alpha - 1].push(if steep {
                        FPoint::new(row, i as f32)
                    } else {
                        FPoint::new(i as f32, row)
                    });
                }
            }
        }
    }
    let c = canvas.draw_color();
    let mode = canvas.blend_mode();
    canvas.set_blend_mode(BlendMode::Blend);
    for (i, bin) in bins.iter().enumerate() {
        if !bin.is_empty() {
            canvas.set_draw_color(Color::RGBA(
                c.r,
                c.g,
                c.b,
                ((i + 1) * c.a as usize / LEVELS) as u8,
            ));
            canvas.draw_points(bin.as_slice())?;
        }
    }
    canvas.set_draw_color(c);
    canvas.set_blend_mode(mode);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdl3::surface::Surface;

    #[test]
    fn closed_strip_covers_each_corner_once() {
        let surface = Surface::new(8, 8, PixelFormat::RGBA32).unwrap();
        let mut canvas = Canvas::from_surface(surface).unwrap();
        let points = [(1., 1.), (6., 1.), (6., 6.), (1., 6.), (1., 1.)].map(|(x, y)| FPoint::new(x, y));
        let mut bins = Default::default();
        stroke_into(&mut canvas, &points, &mut bins).unwrap();
        for corner in &points[..4] {
            assert_eq!(bins[LEVELS - 1].iter().filter(|p| *p == corner).count(), 1, "{corner:?}");
        }
    }

    #[test]
    fn fractional_stroke_splits_coverage_and_restores_canvas() {
        let surface = Surface::new(10, 6, PixelFormat::RGBA32).unwrap();
        let mut canvas = Canvas::from_surface(surface).unwrap();
        canvas.set_draw_color(Color::BLACK);
        canvas.clear();
        canvas.set_blend_mode(BlendMode::None);
        canvas.set_draw_color(Color::WHITE);
        stroke(&mut canvas, &[FPoint::new(1., 2.5), FPoint::new(9., 2.5)]).unwrap();
        assert_eq!(canvas.draw_color(), Color::WHITE);
        assert_eq!(canvas.blend_mode(), BlendMode::None);
        let shot = canvas
            .read_pixels(None)
            .unwrap()
            .convert_format(PixelFormat::RGBA32)
            .unwrap();
        let pitch = shot.pitch() as usize;
        shot.with_lock(|pixels| {
            for y in [2, 3] {
                assert!((125..=129).contains(&pixels[y * pitch + 16]));
            }
        });
    }
}
