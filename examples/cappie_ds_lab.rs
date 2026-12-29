use neuromita::panel::presets::{Book, UseFor};
use std::{env, path::PathBuf};
fn main() -> Result<(), String> {
    let base = PathBuf::from(r"F:\new language\Cappie-Native");
    let lab =
        PathBuf::from(r"F:\new language\neuromita-rust-main\target\role-dialogue-29\deepseek-lab");
    if env::args().nth(1).as_deref() != Some("--for-local-trial")
        || lab.canonicalize().ok() == base.canonicalize().ok()
    {
        return Err("Not a trial".into());
    }
    let configured = Book::open(&base)?;
    let chat = configured
        .cards()
        .into_iter()
        .find(|c| c.chat && c.has_key && c.fields.model == "deepseek-flash")
        .ok_or("Missing DeepSeek chat preset")?;
    let expected = configured.runtime("off")?;
    if !chat.imported
        || chat.modified
        || !matches!(
            expected.endpoint.as_str(),
            "https://api.deepseek.com/chat/completions"
                | "https://api.deepseek.com/v1/chat/completions"
        )
    {
        return Err("Need the same unmodified original DeepSeek preset".into());
    }
    let mut book = Book::open(&lab)?;
    let candidate = book
        .cards()
        .into_iter()
        .find(|c| c.id == chat.id && !c.modified && c.has_key && c.fields == chat.fields)
        .ok_or("scratch preset differs")?;
    book.activate(&candidate.id, UseFor::Chat)?;
    let choice = book.runtime("off")?;
    if choice.endpoint != expected.endpoint || choice.chat.model() != expected.chat.model() {
        return Err("Preset mismatch".into());
    }
    println!(
        "{}\n{}\n{}",
        choice.revision,
        choice.chat.model(),
        choice.endpoint
    );
    Ok(())
}
