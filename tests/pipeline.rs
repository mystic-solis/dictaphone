//! Проверки тракта без UI: декодирование, ресемплинг, хранилище, ASR.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use dictaphone::store::{self, Item, Word};
use dictaphone::{asr, audio};

fn testdata(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join(name)
}

#[test]
fn decode_and_resample_to_16k() {
    let samples = audio::decode_to_16k(&testdata("ru.wav")).expect("decode ru.wav");
    let secs = samples.len() as f32 / store::SAMPLE_RATE as f32;
    assert!(secs > 5.0 && secs < 30.0, "длительность правдоподобна: {secs}");
    let peak = samples.iter().fold(0.0f32, |a, &s| a.max(s.abs()));
    assert!(peak > 0.05, "в сигнале есть речь, peak={peak}");
}

#[test]
fn resample_same_rate_is_identity() {
    let input: Vec<f32> = (0..100).map(|i| (i as f32 / 100.0).sin()).collect();
    assert_eq!(audio::resample(&input, 16_000, 16_000), input);
}

#[test]
fn store_roundtrip() {
    let dir = std::env::temp_dir().join(format!("dictaphone_test_{}", std::process::id()));
    // SAFETY: этот тест единственный, кто трогает переменную окружения.
    unsafe { std::env::set_var("DICTAPHONE_DATA_DIR", &dir) };
    let id = store::new_id();
    let samples: Vec<f32> = (0..16_000).map(|i| ((i as f32) * 0.05).sin() * 0.5).collect();
    store::write_wav(&store::audio_path(&id), &samples).expect("write wav");
    let item = Item {
        id: id.clone(),
        title: "Тест".into(),
        created_at: store::now_unix(),
        duration: 1.0,
        source: "mic".into(),
        origin: String::new(),
        ai_results: Vec::new(),
        transcripts: vec![store::Transcript {
            lang: "ru".into(),
            created_at: store::now_unix(),
            text: "привет".into(),
            words: vec![Word {
                text: "привет".into(),
                start: 0.0,
                end: 0.5,
                join: false,
            }],
        }],
    };
    store::save_item(&item).expect("save meta");
    let lib = store::load_library();
    assert!(lib.iter().any(|i| i.id == id), "запись видна в библиотеке");
    let back = store::read_wav(&store::audio_path(&id)).expect("read back");
    assert_eq!(back.len(), samples.len());
    store::delete_item(&id).expect("delete");
    assert!(!lib.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn finds_audio_files_and_skips_item_dirs() {
    let dir = std::env::temp_dir().join(format!("dictaphone_scan_{}", std::process::id()));
    let sub = dir.join("nested");
    let item = dir.join("123-0");
    std::fs::create_dir_all(&sub).expect("mkdir nested");
    std::fs::create_dir_all(&item).expect("mkdir item");
    std::fs::write(item.join("meta.json"), b"{}").unwrap();
    std::fs::write(item.join("audio.wav"), b"").unwrap();
    std::fs::write(dir.join("a.wav"), b"").unwrap();
    std::fs::write(sub.join("b.ogg"), b"").unwrap();
    std::fs::write(sub.join("note.txt"), b"").unwrap();
    let found = store::find_audio_files(&dir);
    let names: Vec<String> = found
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert!(names.contains(&"a.wav".to_string()), "{names:?}");
    assert!(names.contains(&"b.ogg".to_string()), "{names:?}");
    assert!(!names.contains(&"audio.wav".to_string()), "{names:?}");
    assert!(!names.contains(&"note.txt".to_string()), "{names:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn transcribes_russian_and_english() {
    let cancel = AtomicBool::new(false);
    let mut progress = |_: &str, _: Option<f32>| {};

    // ru.wav (22.05 кГц TTS) → 16 кГц → tinyasr
    let tmp = std::env::temp_dir().join(format!("dictaphone_asr_ru_{}.wav", std::process::id()));
    let samples = audio::decode_to_16k(&testdata("ru.wav")).unwrap();
    store::write_wav(&tmp, &samples).unwrap();
    let ru = asr::transcribe_wav("ru", &tmp, &mut progress, &cancel)
        .expect("asr ru")
        .expect("not cancelled");
    let _ = std::fs::remove_file(&tmp);
    eprintln!("RU: {}", ru.text);
    assert!(ru.words.len() >= 5, "слов достаточно: {}", ru.words.len());
    let lower = ru.text.to_lowercase();
    assert!(
        lower.contains("проверка") || lower.contains("диктофон"),
        "ожидали слова из фразы, получили: {}",
        ru.text
    );

    let tmp = std::env::temp_dir().join(format!("dictaphone_asr_en_{}.wav", std::process::id()));
    let samples = audio::decode_to_16k(&testdata("en.wav")).unwrap();
    store::write_wav(&tmp, &samples).unwrap();
    let en = asr::transcribe_wav("en", &tmp, &mut progress, &cancel)
        .expect("asr en")
        .expect("not cancelled");
    let _ = std::fs::remove_file(&tmp);
    eprintln!("EN: {}", en.text);
    let lower = en.text.to_lowercase();
    assert!(
        lower.contains("voice") || lower.contains("recorder") || lower.contains("test"),
        "ожидали слова из фразы, получили: {}",
        en.text
    );
}