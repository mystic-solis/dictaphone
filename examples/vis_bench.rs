//! Замер стоимости кадра визуализаций.
use dictaphone::vis::{DotSphereParams, SphereParams, Vis, VisMode};

fn main() {
    {
        let mut vis = Vis::new();
        let mut buf = Vec::new();
        for (label, cnt) in [("halo_only(count=0)", 0.0f32), ("count=1", 1.0), ("count=7200", 7200.0)] {
            let sp = SphereParams { count: cnt, dot: 0.5, bright: 0.9, ..SphereParams::default() };
            let t0 = std::time::Instant::now();
            let n = 20;
            for i in 0..n {
                vis.render(333, 620, VisMode::Sphere, i as f32 * 0.033, [0.06, 0.05, 0.04], &sp, &DotSphereParams::default(), [80, 140, 245], [111, 168, 255], [7, 8, 11], &mut buf);
            }
            println!("{}: {:.2} ms/frame", label, t0.elapsed().as_secs_f64() * 1000.0 / n as f64);
        }
    }
    let mut vis = Vis::new();
    for (w, h) in [(215u32, 400u32), (400, 277), (333, 620)] {
        let sp = SphereParams { dot: 0.5, bright: 0.9, ..SphereParams::default() };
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
                    &sp,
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
