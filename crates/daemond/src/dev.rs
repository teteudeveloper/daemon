//! Commands that speak typed text, to evaluate the voice during development.

use std::{path::Path, sync::Arc, time::Instant};

use anyhow::{Context, Result};
use daemon_audio::Speaker;
use daemon_config::{Config, XdgPaths, load_pronunciations};
use daemon_domain::{normalize::Normalizer, speech::VoiceId};
use daemon_speech::{Kokoro, KokoroSettings};

use crate::voice::Voice;

/// Covers what the first stage must read well: numbers, times, acronyms and
/// English terms.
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

/// Leaves room for the rest of the system on a busy machine.
const THREADS: usize = 6;

pub async fn say(
    config: &Config,
    voice: Option<&str>,
    out: Option<&Path>,
    text: &str,
) -> Result<()> {
    let voice = open(config, voice).await?;
    match out {
        Some(file) => write_wav(&voice, text, file).await,
        None => voice.say(text).await,
    }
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
                    &directory.join(format!("{:02}.wav", index + 1)),
                )
                .await?;
            }
            None => voice.say(phrase).await?,
        }
    }
    Ok(())
}

async fn open(config: &Config, voice: Option<&str>) -> Result<Voice> {
    let paths = XdgPaths::from_env()?;
    let id = match voice {
        Some(voice) => voice,
        None => config
            .tts
            .voices
            .get("pt-BR")
            .context("nenhuma voz em português está configurada")?,
    };
    let tts = Kokoro::load(KokoroSettings {
        directory: paths.models_dir().join("kokoro"),
        speed: config.tts.speed,
        threads: THREADS,
    })
    .await?;
    Ok(Voice {
        normalizer: Normalizer::new(load_pronunciations(&paths.pronunciation_file())?),
        tts: Arc::new(tts),
        output: Arc::new(Speaker::new()?),
        id: VoiceId(id.to_owned()),
    })
}

async fn write_wav(voice: &Voice, text: &str, file: &Path) -> Result<()> {
    let started = Instant::now();
    let mut first = None;
    let mut writer = None;
    let mut samples = 0;
    let mut sample_rate = 1;
    for sentence in voice.normalizer.normalize(text)?.sentences() {
        let clip = voice.tts.synthesize(&sentence, &voice.id).await?;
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
