//! Dictionary smoke check: run words through the real Translator and print
//! the events the UI receives. No model needed for dictionary hits.
//!
//! cargo run --example dict_check -- bank went "take off" kubernetes

use std::path::PathBuf;
use std::sync::Arc;

use llm_translate_lib::deploy::manifest::Manifest;
use llm_translate_lib::inference::supervisor::Supervisor;
use llm_translate_lib::translate::dict::Dict;
use llm_translate_lib::translate::scheduler::{TranslateRequest, Translator};

#[tokio::main]
async fn main() {
    let dict = Arc::new(Dict::new(PathBuf::from("resources/dict/ecdict.tsv")));
    let sup = Supervisor::new(Arc::new(|_| {}));
    let tr = Translator::new(sup, Arc::new(Manifest { version: 1, models: Vec::new() }), dict);
    for text in std::env::args().skip(1) {
        println!("== {text}");
        let t0 = std::time::Instant::now();
        tr.translate("check", TranslateRequest { text, direction: None }, |ev| {
            println!("  {}", serde_json::to_string(&ev).unwrap());
        })
        .await;
        println!("  ({:.1} ms)", t0.elapsed().as_secs_f64() * 1000.0);
    }
}
