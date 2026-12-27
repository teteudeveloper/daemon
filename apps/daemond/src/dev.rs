use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context, Result};
use async_trait::async_trait;
use daemon_application::{
    agent::prompt::Background,
    assistant::{Assistant, Parts, matcher, second_look},
    voice::Voice,
};
use daemon_audio::Microphone;
use daemon_config::{Config, XdgPaths, load_pronunciations};
use daemon_domain::{
    action::Tool,
    audio::{AudioClip, AudioError, AudioOutput},
    language::Language,
    listening::{AudioInput, InputMode, SpeechEvent, UtteranceId},
    normalize::{Normalizer, SpeakableText},
    reminder::Notifier,
    speaker::SpeakerRecognizer,
    speech::{
        SpeechToText, SttError, SttHint, SttPass, TextToSpeech, Transcript, TtsError, VoiceId,
    },
};
use daemon_memory::SqliteMemory;
use daemon_speech::{CamPlus, Whisper};
use daemon_system::{AuditLog, DesktopNotifier};
use tokio::sync::{mpsc, watch};

use crate::engines;

const PHRASES: [&str; 20] = [
    "Boa tarde, senhor Carlos. O sistema está pronto.",
    "São 14:30, senhor Carlos.",
    "A reunião é às 9h15 e termina às 13:00.",
    "Hoje é 24/12/2026, véspera de Natal.",
    "O notebook tem 8GB de memória RAM e 16 processadores.",
    "A GPU está com 6 GB, a 62°C, e a CPU em 3,5%.",
    "O disco tem 1,2 TB livres, cerca de 45% do total.",
    "A compra ficou em R$ 1.234,56.",
    "O dólar está em R$ 5,42.",
    "Encontrei 2 pastas, 21 fotos e 1 arquivo.",
    "O arquivo relatorio.pdf foi movido para a lixeira.",
    "Vou mover a pasta Projetos para a lixeira. Confirma, senhor Carlos?",
    "Abrindo o Firefox e o Visual Studio Code.",
    "O Spotify está tocando agora no fone Bluetooth.",
    "O download terminou. A velocidade média foi de 50 MB/s.",
    "Não consegui acessar o GitHub, porque a rede Wi-Fi está desconectada.",
    "O volume está em 40%. Quer que eu aumente?",
    "A atualização do Linux instalou 137 pacotes em 4 minutos.",
    "O endereço IP desta máquina é 192.168.0.10.",
    "Não tenho certeza, senhor Carlos. Prefiro verificar antes de responder.",
];

struct Screen {
    started: Mutex<Instant>,
}

#[async_trait]
impl TextToSpeech for Screen {
    async fn synthesize(&self, text: &SpeakableText, _: &VoiceId) -> Result<AudioClip, TtsError> {
        let elapsed = self
            .started
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .elapsed();
        println!("  [{:>5} ms] {}", elapsed.as_millis(), text.as_str());
        AudioClip::new(vec![0.0], 24_000).map_err(|error| TtsError::Failed(error.to_string()))
    }
}

struct Nothing;

#[async_trait]
impl AudioOutput for Nothing {
    async fn play(&self, _: AudioClip) -> Result<(), AudioError> {
        Ok(())
    }

    async fn drain(&self) -> Result<(), AudioError> {
        Ok(())
    }

    fn stop(&self) {}
}

impl AudioInput for Nothing {
    fn set_mode(&self, _: InputMode) {}

    fn discard(&self, _: UtteranceId) {}
}

#[async_trait]
impl SpeechToText for Nothing {
    async fn transcribe(&self, _: AudioClip, _: SttHint) -> Result<Transcript, SttError> {
        Err(SttError::Failed("não há áudio neste comando".to_owned()))
    }
}

pub fn written(
    config: Config,
    paths: &XdgPaths,
    tts: Arc<dyn TextToSpeech>,
    notifier: Arc<dyn Notifier>,
    tools: Vec<Arc<dyn Tool>>,
    background: Background,
) -> Result<Assistant> {
    let memory = Arc::new(SqliteMemory::new(paths.memory_file()));
    Assistant::new(Parts {
        voice: Voice {
            normalizer: Normalizer::new(load_pronunciations(&paths.pronunciation_file())?),
            tts,
            output: Arc::new(Nothing),
            voices: [
                Language::Portuguese,
                Language::English,
                Language::Spanish,
                Language::Italian,
            ]
            .map(|language| (language, VoiceId(String::new())))
            .into(),
            said: Mutex::default(),
            yielding: watch::Sender::default(),
        },
        stt: Arc::new(Nothing),
        input: Arc::new(Nothing),
        events: mpsc::channel(1).1,
        model: Arc::new(engines::model(&config)?),
        memory: memory.clone(),
        reminders: memory,
        notifier,
        clock: Arc::new(SystemTime::now),
        tools,
        audit: Arc::new(AuditLog::new(paths.audit_file())),
        config,
        config_file: paths.config_file(),
        dictionary: paths.pronunciation_file(),
        status: Arc::default(),
        controls: mpsc::channel(1).1,
        remote: mpsc::channel(1).1,
        background,
        today: || daemon_system::Calendar::now().overview(),
        speaker: None,
        voice_file: paths.runtime_dir().join("no-voice.json"),
        muted_file: paths.muted_file(),
    })
}

pub async fn try_requests(config: Config, requests: &[String]) -> Result<()> {
    let paths = XdgPaths::from_env()?;
    let screen = Arc::new(Screen {
        started: Mutex::new(Instant::now()),
    });
    let tools = engines::tools(
        &config,
        &engines::boundaries(&config, &paths),
        &engines::sandbox(&config, &paths),
    );
    let mut assistant = written(
        config,
        &paths,
        screen.clone(),
        Arc::new(DesktopNotifier),
        tools,
        engines::background(&paths),
    )?;
    for request in requests {
        println!("{request}");
        *screen
            .started
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Instant::now();
        if assistant.answer_written(request).await {
            println!("  (pede confirmação, não executado)");
        }
    }
    assistant.finish().await;
    Ok(())
}

pub async fn say(
    config: &Config,
    voice: Option<&str>,
    out: Option<&Path>,
    text: &str,
    language: Option<&str>,
) -> Result<()> {
    let voice = open(config, voice).await?;
    let language = language.map_or(Language::Portuguese, Language::from_tag);
    if let Some(file) = out {
        return write_wav(&voice, text, &language, file).await;
    }
    let (sender, texts) = mpsc::channel(1);
    let _ = sender.try_send(text.to_owned());
    drop(sender);
    voice.say_all(texts, &language).await.map(drop)
}

pub async fn test_voice(config: &Config, voice: Option<&str>, out: Option<&Path>) -> Result<()> {
    let voice = open(config, voice).await?;
    if let Some(directory) = out {
        std::fs::create_dir_all(directory)
            .with_context(|| format!("não foi possível criar {}", directory.display()))?;
    }
    for (index, phrase) in PHRASES.iter().enumerate() {
        println!("{:>2}. {phrase}", index + 1);
        match out {
            Some(directory) => {
                write_wav(
                    &voice,
                    phrase,
                    &Language::Portuguese,
                    &directory.join(format!("{:02}.wav", index + 1)),
                )
                .await?;
            }
            None => voice.say(phrase, &Language::Portuguese).await?,
        }
    }
    Ok(())
}

async fn open(config: &Config, voice: Option<&str>) -> Result<Voice> {
    let environment = engines::onnx_environment()?;
    engines::voice(config, &XdgPaths::from_env()?, &environment, voice).await
}

async fn examine(config: &Config, whisper: &Whisper, clip: &AudioClip) -> Result<bool> {
    let first_look = matcher(config);
    let second_look = second_look(config, &first_look);
    let mut called = true;
    let mut vocabulary = config.stt.vocabulary.clone();
    vocabulary.extend(daemon_system::installed_applications());
    let vocabulary: Arc<str> = vocabulary.join(", ").into();
    for (pass, matcher) in [
        (SttPass::Wake, &first_look),
        (SttPass::CarefulWake, &first_look),
        (SttPass::Full, &second_look),
    ] {
        let started = Instant::now();
        let hint = SttHint {
            pass,
            default_language: Language::from_tag(&config.assistant.default_language),
            assistant_name: Some(config.assistant.name.clone()),
            vocabulary: vocabulary.clone(),
        };
        let transcript = whisper.transcribe(clip.clone(), hint).await?;
        let found = matcher.find(&transcript.text).is_some();
        called &= found || pass == SttPass::CarefulWake;
        println!(
            "  {pass:?}: {} [{} {:.2}, {} ms] {}",
            if found { "NOME" } else { "----" },
            transcript.language,
            transcript.language_confidence,
            started.elapsed().as_millis(),
            transcript.text
        );
    }
    Ok(called)
}

fn read_clip(file: &Path) -> Result<AudioClip> {
    let mut reader = hound::WavReader::open(file)?;
    let samples = reader
        .samples::<i16>()
        .map(|sample| sample.map(|sample| f32::from(sample) / f32::from(i16::MAX)))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(AudioClip::new(samples, reader.spec().sample_rate)?)
}

pub async fn hear(config: &Config, files: &[PathBuf]) -> Result<()> {
    let whisper = engines::transcriber(config, &XdgPaths::from_env()?).await?;
    let mut called = 0;
    for file in files {
        println!("{}", file.display());
        let clip = read_clip(file)?;
        called += usize::from(examine(config, &whisper, &clip).await?);
    }
    println!("nome reconhecido em {called} de {}", files.len());
    Ok(())
}

pub async fn compare_voices(files: &[PathBuf]) -> Result<()> {
    let model = XdgPaths::from_env()?.speaker_model();
    let recognizer = CamPlus::load(&engines::onnx_environment()?, &model)?;
    let mut prints = Vec::new();
    for file in files {
        let started = Instant::now();
        let print = recognizer.print(read_clip(file)?).await?;
        println!("{} ({:?})", file.display(), started.elapsed());
        prints.push(print);
    }
    for (index, print) in prints.iter().enumerate() {
        let row: Vec<String> = prints
            .iter()
            .map(|other| format!("{:5.2}", print.similarity(other)))
            .collect();
        println!("{index:3} {}", row.join(" "));
    }
    Ok(())
}

pub async fn test_wake(config: &Config) -> Result<()> {
    let paths = XdgPaths::from_env()?;
    let whisper = engines::transcriber(config, &paths).await?;
    let (_microphone, mut events) = Microphone::start(
        engines::onnx_environment()?,
        paths.models_dir().join("silero/silero_vad.onnx"),
        paths.runtime_dir(),
        InputMode::Listening,
        Duration::from_millis(700),
    )?;
    println!("Pode falar. Ctrl+C encerra.");
    let (mut called, mut total) = (0, 0);
    while let Some(event) = events.recv().await {
        if let SpeechEvent::Finished { clip, .. } = event {
            total += 1;
            called += usize::from(examine(config, &whisper, &clip).await?);
            println!("nome reconhecido em {called} de {total}");
        }
    }
    Ok(())
}

async fn write_wav(voice: &Voice, text: &str, language: &Language, file: &Path) -> Result<()> {
    let started = Instant::now();
    let mut first = None;
    let mut writer = None;
    let mut samples = 0;
    let mut sample_rate = 1;
    let id = voice
        .voices
        .get(language)
        .with_context(|| format!("nenhuma voz para o idioma {language}"))?;
    for sentence in voice.normalizer.normalize_in(text, language)?.sentences() {
        let clip = voice.tts.synthesize(&sentence, id).await?;
        first.get_or_insert_with(|| started.elapsed());
        sample_rate = clip.sample_rate();
        samples += clip.samples().len();
        let writer = match &mut writer {
            Some(writer) => writer,
            empty => empty.insert(hound::WavWriter::create(
                file,
                hound::WavSpec {
                    channels: 1,
                    sample_rate,
                    bits_per_sample: 16,
                    sample_format: hound::SampleFormat::Int,
                },
            )?),
        };
        for sample in clip.samples() {
            writer.write_sample((sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16)?;
        }
    }
    if let Some(writer) = writer {
        writer.finalize()?;
    }
    println!(
        "    {:.1} s de áudio; primeira frase em {} ms, tudo em {} ms",
        samples as f64 / f64::from(sample_rate),
        first.unwrap_or_default().as_millis(),
        started.elapsed().as_millis()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_test_phrase_can_be_read() {
        let pronunciations = daemon_config::parse_pronunciations("").unwrap();
        let normalizer = Normalizer::new(pronunciations);
        for phrase in PHRASES {
            let text = normalizer.normalize(phrase).unwrap();
            assert!(
                !text.as_str().contains(|c: char| c.is_numeric()),
                "{phrase}"
            );
        }
    }
}
