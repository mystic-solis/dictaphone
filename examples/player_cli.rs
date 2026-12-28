//! Проверка плеера: старт, позиция, скорость, перемотка.
use dictaphone::{audio, store};

fn main() {
    let dir = store::recordings_dir();
    let mut items = store::load_library_in(&dir);
    if items.is_empty() {
        println!("нет записей в {}", dir.display());
        return;
    }
    let first = items.remove(0);
    let path = store::audio_path_in(&dir, &first.id);
    let samples = store::read_wav(&path).expect("wav");
    println!(
        "item={} dur_item={:.2}s samples={} dur_calc={:.2}s",
        first.id,
        first.duration,
        samples.len(),
        samples.len() as f32 / 16000.0
    );
    let p = audio::Player::play(samples, first.id.clone()).expect("player");
    println!("dur_player={:.2} pos0={:.2} playing={}", p.duration(), p.position(), p.is_playing());
    p.set_playing(true);
    for i in 0..8 {
        std::thread::sleep(std::time::Duration::from_millis(250));
        println!("t={}ms pos={:.2} prog={:.3} playing={}", i * 250, p.position(), p.progress(), p.is_playing());
    }
    p.set_speed(2.0);
    std::thread::sleep(std::time::Duration::from_millis(500));
    println!("2x pos={:.2} prog={:.3}", p.position(), p.progress());
    p.seek_frac(0.5);
    println!("seek 0.5 pos={:.2} prog={:.3}", p.position(), p.progress());
    println!("wave bars={} first={:.2}", p.waveform().len(), p.waveform().first().copied().unwrap_or(0.0));
    p.set_playing(false);
}
