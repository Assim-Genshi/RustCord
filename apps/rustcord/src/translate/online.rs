//! Translating online, for those who pick that engine in the Translate
//! plugin's settings, which say where the text goes: to MyMemory, whose engine
//! copes with slang and abbreviations ("slv mn, cm c ta bro?"), and to Google
//! Translate for what MyMemory can't do. Only the prose is sent: mentions,
//! links, emoji and code stay here, as with the offline models.

use super::{detect, identifier, network, prose, tag, Held, Job, Piece, State};
use std::time::{Duration, Instant};

/// MyMemory's longest text, in bytes.
const MYMEMORY_LONGEST: usize = 500;
/// How long MyMemory is left alone once its free quota for the day is used up.
const QUOTA_PAUSE: Duration = Duration::from_secs(60 * 60);
/// One request at most, and all of a message's.
const TIMEOUT: Duration = Duration::from_secs(15);
const DEADLINE: Duration = Duration::from_secs(40);
/// "Undetermined": a language RustCord has no name for.
const UNKNOWN: &str = "und";

pub(super) fn translate(job: &Job, pieces: &[Piece], held: &mut Held, send: &dyn Fn(State)) -> Result<State, String> {
    send(State::Working);
    // (All of the message tells its language better than a piece of it. Google
    // tells one RustCord can't.)
    let from = match job.from {
        Some(from) => Some(from),
        None => detect(identifier(held), &prose(pieces), &job.context),
    };
    if from == Some(job.to) {
        return Ok(State::Same(job.to));
    }
    let until = Instant::now() + DEADLINE;
    let mut out = String::with_capacity(job.text.len());
    let mut languages = Vec::new();
    for piece in pieces {
        let core = piece.text.trim();
        if !piece.translate || core.is_empty() {
            out.push_str(piece.text);
            continue;
        }
        if Instant::now() > until {
            return Err(failed(&"timed out"));
        }
        let (text, language) = run(held, core, from, job.to)?;
        languages.push(language);
        let (lead, trail) = (piece.text.len() - piece.text.trim_start().len(), piece.text.trim_end().len());
        out.push_str(&piece.text[..lead]);
        out.push_str(&text);
        out.push_str(&piece.text[trail..]);
    }
    // (Never an empty translation in a message's or a message box's place.)
    if out.trim().is_empty() {
        return Err(crate::i18n::tr("The translation came out empty").to_string());
    }
    Ok(match source(&languages, job.to) {
        Some(from) => State::Done { text: out, from },
        None => State::Same(job.to),
    })
}

/// What the message was translated from: the first of its runs' languages that
/// isn't the one it went into. None when every run was in that already.
fn source(languages: &[&'static str], to: &str) -> Option<&'static str> {
    languages.iter().copied().find(|l| *l != to)
}

/// One run of prose, translated, and the language it's in.
fn run(held: &mut Held, text: &str, from: Option<&'static str>, to: &'static str) -> Result<(String, &'static str), String> {
    let quota = held.mymemory_again.is_none_or(|at| Instant::now() >= at);
    // (MyMemory has to be told the language.)
    if let Some(from) = from.filter(|_| quota && text.len() <= MYMEMORY_LONGEST) {
        match mymemory(held, text, from, to) {
            Ok(translated) => return Ok((translated, from)),
            Err(Refused::Quota) => held.mymemory_again = Some(Instant::now() + QUOTA_PAUSE),
            Err(Refused::Other(e)) => log::info!("translate: MyMemory couldn't ({e}), asking Google"),
        }
    }
    google(held, text, from, to)
}

#[derive(Debug, PartialEq)]
enum Refused {
    Quota,
    Other(String),
}

/// MyMemory's API: no key, and a free quota a day.
fn mymemory(held: &mut Held, text: &str, from: &str, to: &str) -> Result<String, Refused> {
    let pair = format!("{}|{}", web_tag(from), web_tag(to));
    let (runtime, client) = network(&mut held.net).map_err(Refused::Other)?;
    let answer = runtime.block_on(async {
        let answer = client.get("https://api.mymemory.translated.net/get").query(&[("q", text), ("langpair", &pair)]).timeout(TIMEOUT).send().await?;
        let status = answer.status();
        answer.text().await.map(|body| (status, body))
    });
    // (An error names the address asked, which holds the message.)
    let (status, body) = answer.map_err(|e| Refused::Other(e.without_url().to_string()))?;
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(Refused::Quota);
    }
    parse_mymemory(&body)
}

/// MyMemory's answer. What went wrong comes where the translation would be,
/// with a `responseStatus` (a number, or text) that isn't 200.
fn parse_mymemory(body: &str) -> Result<String, Refused> {
    let unexpected = || Refused::Other("unexpected answer".into());
    let answer: serde_json::Value = serde_json::from_str(body).map_err(|_| unexpected())?;
    let status = &answer["responseStatus"];
    let status = status.as_u64().or_else(|| status.as_str()?.parse().ok());
    if answer["quotaFinished"].as_bool() == Some(true) || status == Some(429) {
        return Err(Refused::Quota);
    }
    if status != Some(200) {
        return Err(Refused::Other(format!("status {}", status.unwrap_or(0))));
    }
    let text = answer["responseData"]["translatedText"].as_str().unwrap_or_default();
    // (Its translations come from web pages too, with their escapes.)
    let text = text.replace("&#39;", "'").replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
    if text.trim().is_empty() {
        return Err(unexpected());
    }
    Ok(text)
}

fn failed(e: &dyn std::fmt::Display) -> String {
    crate::i18n::trf("Google Translate couldn't translate this ({e})", &[("e", e)])
}

/// Google Translate, by the address its web page's widgets use (Vencord's
/// Translate does too): no key.
fn google(held: &mut Held, text: &str, from: Option<&str>, to: &str) -> Result<(String, &'static str), String> {
    let (runtime, client) = network(&mut held.net)?;
    let answer = runtime.block_on(async {
        // (As a form: Google soon refuses the same in an address, with 429.)
        let form = [("client", "gtx"), ("sl", from.map_or("auto", web_tag)), ("tl", web_tag(to)), ("dt", "t"), ("q", text)];
        client.post("https://translate.googleapis.com/translate_a/single").form(&form).timeout(TIMEOUT).send().await?.error_for_status()?.text().await
    });
    let body = answer.map_err(|e| failed(&e.without_url()))?;
    parse_google(&body).ok_or_else(|| failed(&"unexpected answer"))
}

/// Google's answer, `[[["translated", "original", …], …], …, "pt", …]`: a list
/// of sentences, then the language they're in.
fn parse_google(body: &str) -> Option<(String, &'static str)> {
    let answer: serde_json::Value = serde_json::from_str(body).ok()?;
    let mut text = String::new();
    for sentence in answer.get(0)?.as_array()? {
        // (The last can be about pronunciation, with no translation.)
        text.push_str(sentence.get(0)?.as_str().unwrap_or_default());
    }
    let language = match answer.get(2).and_then(|l| l.as_str()).unwrap_or_default() {
        "zh-CN" => "zh-Hans",
        "zh-TW" => "zh-Hant",
        "no" => "nb",
        other => tag(other).unwrap_or(UNKNOWN),
    };
    (!text.is_empty()).then_some((text, language))
}

/// A language as both services spell it.
fn web_tag(tag: &str) -> &str {
    match tag {
        "zh-Hans" => "zh-CN",
        "zh-Hant" => "zh-TW",
        "nb" => "no",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mymemorys_errors_are_not_translations() {
        let good = r#"{"responseData":{"translatedText":"Hey, bro, how&#39;s it going?","match":0.85},"quotaFinished":false,"responseStatus":200}"#;
        assert_eq!(parse_mymemory(good), Ok("Hey, bro, how's it going?".to_string()));
        for quota in [
            r#"{"responseData":{"translatedText":"MYMEMORY WARNING: YOU USED ALL AVAILABLE FREE TRANSLATIONS FOR TODAY."},"quotaFinished":true,"responseStatus":200}"#,
            r#"{"responseData":{"translatedText":"MYMEMORY WARNING"},"quotaFinished":false,"responseStatus":"429"}"#,
        ] {
            assert_eq!(parse_mymemory(quota), Err(Refused::Quota));
        }
        for bad in [
            r#"{"responseData":{"translatedText":"QUERY LENGTH LIMIT EXCEEDED. MAX ALLOWED QUERY : 500 CHARS"},"quotaFinished":false,"responseStatus":"403"}"#,
            r#"{"responseData":{"translatedText":"'XX' IS AN INVALID TARGET LANGUAGE"},"responseStatus":"403"}"#,
            r#"{"responseData":{"translatedText":""},"responseStatus":200}"#,
            "<html>Sorry</html>",
        ] {
            assert!(matches!(parse_mymemory(bad), Err(Refused::Other(_))), "{bad}");
        }
    }

    #[test]
    fn googles_answer_is_sentences_and_a_language() {
        let body = r#"[[["Where was that bug? ","sb onde tava esse bug? ",null,null,3],["It was hard to debug","tava difícil de debuggar",null,null,3]],null,"pt",null,null,null,null,[]]"#;
        assert_eq!(parse_google(body), Some(("Where was that bug? It was hard to debug".to_string(), "pt")));
        assert_eq!(parse_google(r#"[[["你好","hello",null,null,1],[null,null,"Nǐ hǎo"]],null,"zh-CN"]"#), Some(("你好".to_string(), "zh-Hans")));
        assert_eq!(parse_google(r#"[[["hi","x"]],null,"xx-new"]"#), Some(("hi".to_string(), UNKNOWN)));
        assert_eq!(parse_google("<html>Sorry...</html>"), None);
        assert_eq!(parse_google("[[],null,\"en\"]"), None);
    }

    #[test]
    fn a_first_line_already_in_the_language_doesnt_end_it() {
        assert_eq!(source(&["en", "pt", "en"], "en"), Some("pt"));
        assert_eq!(source(&["en", "en"], "en"), None);
        assert_eq!(source(&[UNKNOWN], "en"), Some(UNKNOWN));
    }
}
