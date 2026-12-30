pub fn wav(path: &str) -> cybervoice::Result<(i32, Vec<f32>)> {
    let mut input = hound::WavReader::open(path).map_err(|e| e.to_string())?;
    let spec = input.spec();
    if spec.channels != 1 {
        return Err("Expected mono WAV".into());
    }
    let samples = match spec.sample_format {
        hound::SampleFormat::Float => input.samples::<f32>().collect::<Result<Vec<_>, _>>(),
        hound::SampleFormat::Int => {
            let scale = 2f32.powi(i32::from(spec.bits_per_sample) - 1);
            input
                .samples::<i32>()
                .map(|n| n.map(|v| v as f32 / scale))
                .collect::<Result<Vec<_>, _>>()
        }
    };
    Ok((spec.sample_rate as i32, samples.map_err(|e| e.to_string())?))
}
