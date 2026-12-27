use std::path::Path;

use daemon_domain::audio::AudioError;
use ort::{environment::Environment, session::Session, value::Tensor};

use crate::segmenter::{FRAME, SAMPLE_RATE};

/// The model also looks at the end of the previous frame.
const CONTEXT: usize = 64;
const STATE_SHAPE: [usize; 3] = [2, 1, 128];

/// Silero voice activity detector.
pub(crate) struct VoiceDetector {
    session: Session,
    state: Vec<f32>,
    context: Vec<f32>,
}

impl VoiceDetector {
    pub fn load(environment: &Environment, model: &Path) -> Result<Self, AudioError> {
        if !model.is_file() {
            return Err(AudioError::Capture(format!(
                "{} não existe; execute scripts/download-models.sh",
                model.display()
            )));
        }
        let session = open(environment, model).map_err(failed)?;
        Ok(Self {
            session,
            state: vec![0.0; STATE_SHAPE.iter().product()],
            context: vec![0.0; CONTEXT],
        })
    }

    pub fn reset(&mut self) {
        self.state.fill(0.0);
        self.context.fill(0.0);
    }

    /// Probability that a frame contains speech.
    pub fn probability(&mut self, frame: &[f32]) -> Result<f32, AudioError> {
        self.infer(frame).map_err(failed)
    }

    fn infer(&mut self, frame: &[f32]) -> ort::Result<f32> {
        let mut input = Vec::with_capacity(CONTEXT + FRAME);
        input.extend_from_slice(&self.context);
        input.extend_from_slice(frame);
        self.context
            .copy_from_slice(&input[input.len() - CONTEXT..]);

        let outputs = self.session.run(ort::inputs![
            "input" => Tensor::from_array(([1, input.len()], input))?,
            "state" => Tensor::from_array((STATE_SHAPE, self.state.clone()))?,
            "sr" => Tensor::from_array(([1_usize; 0], vec![i64::from(SAMPLE_RATE)]))?,
        ])?;
        let (_, state) = outputs["stateN"].try_extract_tensor::<f32>()?;
        self.state.copy_from_slice(state);
        let (_, probability) = outputs["output"].try_extract_tensor::<f32>()?;
        Ok(probability.first().copied().unwrap_or_default())
    }
}

fn open(environment: &Environment, model: &Path) -> ort::Result<Session> {
    Session::builder(environment)?
        .with_intra_threads(1)?
        .with_inter_threads(1)?
        .commit_from_file(model)
}

fn failed(error: ort::Error) -> AudioError {
    AudioError::Capture(format!("detecção de voz: {error}"))
}
