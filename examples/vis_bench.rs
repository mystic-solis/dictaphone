//! Замер стоимости кадра визуализаций.
use dictaphone::vis::{DotSphereParams, SphereParams, Vis, VisMode};

fn main() {
    let mut vis = Vis::new();
    for (w, h) in [(215u32, 400u32), (400, 277)] {
        for mode in [VisMode::Sphere, VisMode::DotSphere] {
            let mut buf = Vec::new();
            let t0 = std::time::Instant::now();
            let n = 15;
            for i in 0..n {
                vis.render(
                    w,
                    h,
                    mode,
                    i as f32 * 0.033,
                    [0.6, 0.5, 0.4],
                    &SphereParams::default(),
                    &DotSphereParams::default(),
                    [80, 140, 245],
                    [111, 168, 255],
                    [7, 8, 11],
                    &mut buf,
                );
            }
            println!(
                "{mode:?} {w}x{h}: {:.2} ms/frame",
                t0.elapsed().as_secs_f64() * 1000.0 / n as f64
            );
        }
    }
}
