//! Depuração: lista dispositivos de áudio e mostra amostras cruas do default.
//! Rodar: cargo test -p audiolan-audio --test devices -- --nocapture

use cpal::traits::{DeviceTrait, HostTrait};

#[test]
#[ignore]
fn list_devices_and_raw_samples() {
    let host = cpal::default_host();
    println!("host: {:?}", host.id());

    println!("-- saída --");
    for d in host.output_devices().unwrap() {
        println!("  {:?}", d.name());
    }
    println!("-- entrada --");
    for d in host.input_devices().unwrap() {
        println!("  {:?}", d.name());
    }

    let dev = host.default_input_device().unwrap();
    println!("default input: {:?}", dev.name());
    let ranges = dev.supported_input_configs().unwrap();
    for r in ranges {
        println!(
            "  cfg: ch={} fmt={:?} rate={}..={}",
            r.channels(),
            r.sample_format(),
            r.min_sample_rate().0,
            r.max_sample_rate().0
        );
    }

    // Amostras cruas por 1 s.
    use cpal::traits::StreamTrait;
    use std::sync::{Arc, Mutex};
    let samples: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::new()));
    let s2 = samples.clone();
    let cfg: cpal::StreamConfig = cpal::SupportedStreamConfig::new(
        1u16,
        cpal::SampleRate(48000),
        cpal::SupportedBufferSize::Range { min: 0, max: 0 },
        cpal::SampleFormat::F32,
    )
    .into();
    let stream = dev
        .build_input_stream(
            &cfg,
            move |d: &[f32], _| {
                let mut s = s2.lock().unwrap();
                if s.len() < 48000 {
                    s.extend_from_slice(d);
                }
            },
            |e| eprintln!("err: {e}"),
            None,
        )
        .unwrap();
    stream.play().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1200));
    drop(stream);

    let s = samples.lock().unwrap();
    println!("coletados {} samples", s.len());
    println!("primeiros 16: {:?}", &s[..16.min(s.len())]);
    let peak = s.iter().fold(0.0f32, |a, &b| a.max(b.abs()));
    let rms = (s.iter().map(|x| x * x).sum::<f32>() / s.len().max(1) as f32).sqrt();
    println!("peak={peak:.6} rms={rms:.6}");
}
