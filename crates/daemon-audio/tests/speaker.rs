//! Needs a real audio device, so it only runs on request:
//! `cargo test -p daemon-audio -- --ignored`. It plays silence.

use std::time::{Duration, Instant};

use daemon_audio::Speaker;
use daemon_domain::audio::{AudioClip, AudioOutput};

fn silence(seconds: usize) -> AudioClip {
    AudioClip::new(vec![0.0; 24_000 * seconds], 24_000).unwrap_or_else(|error| panic!("{error}"))
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs an audio device"]
async fn plays_in_real_time_and_stops_at_once() {
    let speaker = Speaker::new().unwrap();

    let started = Instant::now();
    speaker.play(silence(1)).await.unwrap();
    speaker.drain().await.unwrap();
    let elapsed = started.elapsed();
    assert!(elapsed > Duration::from_millis(900), "{elapsed:?}");
    assert!(elapsed < Duration::from_millis(2500), "{elapsed:?}");

    let stop = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        speaker.stop();
        Instant::now()
    };
    let (played, stopped_at) = tokio::join!(speaker.play(silence(5)), stop);
    played.unwrap();
    let reaction = stopped_at.elapsed();
    assert!(reaction < Duration::from_millis(200), "{reaction:?}");

    speaker.play(silence(1)).await.unwrap();
    speaker.drain().await.unwrap();
}
