//! Проверка ИИ-обработки: локальная модель через llama-cli или облачный API.
//! Запуск: ai_cli <model.gguf> ["текст расшифровки"]

use dictaphone::llm::{LlmConfig, process};
use dictaphone::store;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let model = args.get(1).cloned().unwrap_or_default();
    let text = args.get(2).cloned().unwrap_or_else(|| {
        "так значит нужно купить молоко два литра хлеб яйца десять штук и ещё позвонить маме \
         в семь часов вечера и забрать посылку завтра"
            .to_string()
    });
    let mut cfg = LlmConfig::default();
    if !model.is_empty() {
        cfg.local_model = model;
    }
    cfg.threads = 8;
    cfg.max_tokens = 512;
    let acts = store::default_ai_actions();
    let mut action = acts[0].clone();
    if let Some(p) = args.get(3) {
        action.prompt = p.clone();
    }
    let action = &action;
    println!("model: {}\naction: {}\n...", cfg.local_model, action.name);
    let t0 = std::time::Instant::now();
    match process(&text, &action.prompt, &cfg) {
        Ok(md) => {
            println!("--- {:.2} s ---\n{md}", t0.elapsed().as_secs_f32());
        }
        Err(e) => println!("ERROR: {e}"),
    }
}
