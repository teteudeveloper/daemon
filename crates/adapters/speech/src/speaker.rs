use std::{
    fmt,
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

use async_trait::async_trait;
use daemon_domain::{
    audio::AudioClip,
    speaker::{SpeakerError, SpeakerRecognizer, VoicePrint},
};
use ort::{environment::Environment, session::Session, value::Tensor};

use crate::filterbank::{BANDS, Filterbank};

const SAMPLE_RATE: u32 = 16_000;
const THREADS: usize = 2;

struct Engine {
    session: Session,
    filterbank: Filterbank,
}

#[derive(Clone)]
pub struct CamPlus(Arc<Mutex<Engine>>);

impl fmt::Debug for CamPlus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CamPlus").finish_non_exhaustive()
    }
}

impl CamPlus {
    pub fn load(environment: &Environment, model: &Path) -> Result<Self, SpeakerError> {
        if !model.is_file() {
            return Err(SpeakerError(format!(
                "{} não existe; execute scripts/download-models.sh",
                model.display()
            )));
        }
        Ok(Self(Arc::new(Mutex::new(Engine {
            session: open(environment, model).map_err(failed)?,
            filterbank: Filterbank::new(),
        }))))
    }
}

fn open(environment: &Environment, model: &Path) -> ort::Result<Session> {
    Session::builder(environment)?
        .with_intra_threads(THREADS)?
        .with_inter_threads(1)?
        .commit_from_file(model)
}

impl Engine {
    fn print(&mut self, clip: &AudioClip) -> Result<VoicePrint, SpeakerError> {
        if clip.sample_rate() != SAMPLE_RATE {
            return Err(SpeakerError(format!("{} Hz", clip.sample_rate())));
        }
        let features = self.filterbank.features(clip.samples());
        if features.is_empty() {
            return Err(SpeakerError("fala curta demais".to_owned()));
        }
        let values = self.infer(features).map_err(failed)?;
        VoicePrint::new(values).ok_or_else(|| SpeakerError("resultado inválido".to_owned()))
    }

    fn infer(&mut self, features: Vec<f32>) -> ort::Result<Vec<f32>> {
        let shape = [1, features.len() / BANDS, BANDS];
        let outputs = self
            .session
            .run(ort::inputs![Tensor::from_array((shape, features))?])?;
        let (_, values) = outputs[0].try_extract_tensor::<f32>()?;
        Ok(values.to_vec())
    }
}

#[async_trait]
impl SpeakerRecognizer for CamPlus {
    async fn print(&self, clip: AudioClip) -> Result<VoicePrint, SpeakerError> {
        let engine = Arc::clone(&self.0);
        tokio::task::spawn_blocking(move || {
            engine
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .print(&clip)
        })
        .await
        .map_err(|error| SpeakerError(error.to_string()))?
    }
}

fn failed(error: ort::Error) -> SpeakerError {
    SpeakerError(error.to_string())
}
