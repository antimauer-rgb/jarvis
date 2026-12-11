//! Natywne rozpoznawanie mowy Windows (Windows.Media.SpeechRecognition).
//! Działa bez klucza API i bez przeglądarki. Wymaga w Windows włączonego
//! "Rozpoznawania mowy online" (Prywatność > Mowa) i dostępu aplikacji do mikrofonu.

use serde_json::json;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter};
use windows::core::HSTRING;
use windows::Foundation::TypedEventHandler;
use windows::Globalization::Language;
use windows::Media::SpeechRecognition::*;

struct Holder(SpeechRecognizer);
// SpeechRecognizer jest obiektem agile (wolnowątkowym), można go trzymać między wątkami.
unsafe impl Send for Holder {}
unsafe impl Sync for Holder {}

#[derive(Default)]
pub struct Stt {
    rec: Mutex<Option<Holder>>,
}

fn e<T: std::fmt::Display>(x: T) -> String {
    x.to_string()
}

fn friendly(msg: String) -> String {
    if msg.contains("80045509") || msg.to_lowercase().contains("privacy") {
        "Windows blokuje rozpoznawanie mowy. Włącz: Ustawienia > Prywatność i zabezpieczenia > Mowa > Rozpoznawanie mowy online.".into()
    } else if msg.contains("80070005") || msg.to_lowercase().contains("access is denied") {
        "Brak dostępu do mikrofonu. Włącz: Ustawienia > Prywatność i zabezpieczenia > Mikrofon > Zezwalaj aplikacjom klasycznym.".into()
    } else {
        msg
    }
}

pub fn stop(stt: &Stt) {
    let h = stt.rec.lock().unwrap().take();
    if let Some(h) = h {
        if let Ok(session) = h.0.ContinuousRecognitionSession() {
            if let Ok(op) = session.StopAsync() {
                let _ = op.get();
            }
        }
    }
}

pub fn start(app: AppHandle, stt: Arc<Stt>) -> Result<(), String> {
    stop(&stt);
    start_inner(app, &stt).map_err(friendly)
}

fn start_inner(app: AppHandle, stt: &Stt) -> Result<(), String> {
    let lang = Language::CreateLanguage(&HSTRING::from("pl-PL")).map_err(e)?;
    let rec = SpeechRecognizer::Create(&lang).map_err(e)?;

    let constraint = SpeechRecognitionTopicConstraint::Create(
        SpeechRecognitionScenario::Dictation,
        &HSTRING::from("dictation"),
    )
    .map_err(e)?;
    rec.Constraints().map_err(e)?.Append(&constraint).map_err(e)?;

    let compiled = rec.CompileConstraintsAsync().map_err(e)?.get().map_err(e)?;
    let status = compiled.Status().map_err(e)?;
    if status != SpeechRecognitionResultStatus::Success {
        return Err(format!("Nie udało się przygotować rozpoznawania mowy ({:?}).", status));
    }

    // półprodukty (to, co właśnie mówisz)
    let a = app.clone();
    rec.HypothesisGenerated(&TypedEventHandler::new(
        move |_s: &Option<SpeechRecognizer>, args: &Option<SpeechRecognitionHypothesisGeneratedEventArgs>| {
            if let Some(args) = args {
                if let Ok(h) = args.Hypothesis() {
                    if let Ok(t) = h.Text() {
                        let _ = a.emit("stt-hypothesis", json!({ "text": t.to_string() }));
                    }
                }
            }
            Ok(())
        },
    ))
    .map_err(e)?;

    let session = rec.ContinuousRecognitionSession().map_err(e)?;

    // wyniki końcowe
    let a = app.clone();
    session
        .ResultGenerated(&TypedEventHandler::new(
            move |_s: &Option<SpeechContinuousRecognitionSession>,
                  args: &Option<SpeechContinuousRecognitionResultGeneratedEventArgs>| {
                if let Some(args) = args {
                    if let Ok(r) = args.Result() {
                        let rejected = r
                            .Confidence()
                            .map(|c| c == SpeechRecognitionConfidence::Rejected)
                            .unwrap_or(false);
                        if let Ok(t) = r.Text() {
                            let txt = t.to_string();
                            if !rejected && !txt.trim().is_empty() {
                                let _ = a.emit("stt-result", json!({ "text": txt }));
                            }
                        }
                    }
                }
                Ok(())
            },
        ))
        .map_err(e)?;

    // koniec sesji (np. po ciszy) - frontend ją wznowi
    let a = app.clone();
    session
        .Completed(&TypedEventHandler::new(
            move |_s: &Option<SpeechContinuousRecognitionSession>,
                  args: &Option<SpeechContinuousRecognitionCompletedEventArgs>| {
                let st = args
                    .as_ref()
                    .and_then(|x| x.Status().ok())
                    .map(|s| format!("{:?}", s))
                    .unwrap_or_default();
                let _ = a.emit("stt-ended", json!({ "status": st }));
                Ok(())
            },
        ))
        .map_err(e)?;

    session.StartAsync().map_err(e)?.get().map_err(e)?;
    *stt.rec.lock().unwrap() = Some(Holder(rec));
    Ok(())
}
