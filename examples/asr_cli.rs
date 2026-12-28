//! CLI-проверка тракта без UI: декодирование файла → 16 кГц → tinyasr.
//!
//! `cargo run --bin asr_cli -- <файл> [язык]`

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use dictaphone::{asr, audio};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(file) = args.first() else {
        eprintln!("usage: asr_cli <audio-file> [ru|en|uk]");
        std::process::exit(2);
    };
    let lang = args.get(1).cloned().unwrap_or_else(|| "ru".to_string());
    let path = PathBuf::from(file);
    let t0 = std::time::Instant::now();
    let samples = match audio::decode_to_16k(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("decode error: {e}");
            std::process::exit(1);
        }
    };
    eprintln!(
        "decoded {:.2} s → 16 kHz in {:.2} s",
        samples.len() as f32 / 16000.0,
        t0.elapsed().as_secs_f32()
    );
    // Кладём WAV 16к во временный файл — тот же путь, что и у приложения.
    let tmp = std::env::temp_dir().join(format!("asr_cli_{}.wav", std::process::id()));
    if let Err(e) = dictaphone::store::write_wav(&tmp, &samples) {
        eprintln!("wav error: {e}");
        std::process::exit(1);
    }
    let t1 = std::time::Instant::now();
    let mut on_progress = |stage: &str, frac: Option<f32>| {
        eprintln!("{stage} {:.0}%", frac.unwrap_or(0.0) * 100.0);
    };
    let cancel = AtomicBool::new(false);
    let result = asr::transcribe_wav(&lang, &tmp, &mut on_progress, &cancel);
    let _ = std::fs::remove_file(&tmp);
    match result {
        Ok(Some(tr)) => {
            println!("lang: {}", tr.lang);
            println!("words: {}", tr.words.len());
            println!("text: {}", tr.text);
            for w in &tr.words {
                println!("  {:>6.2}–{:>6.2}  {}", w.start, w.end, w.text);
            }
            eprintln!("asr took {:.2} s", t1.elapsed().as_secs_f32());
        }
        Ok(None) => eprintln!("cancelled"),
        Err(e) => {
            eprintln!("asr error: {e}");
            std::process::exit(1);
        }
    }
}
