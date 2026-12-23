use super::{CHUNK_SAMPLES, MAX_CHUNKS, Result, command, err};
use half::f16;
use std::{
    io::Read,
    path::Path,
    process::{Child, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
};

pub(super) enum Waveform {
    Cpu(Vec<f32>),
    Cuda(Vec<f16>),
}

pub(super) struct Batch {
    pub samples: usize,
    pub shape: [usize; 2],
    pub waveform: Waveform,
}

impl Batch {
    pub(super) fn prepare(chunks: Vec<Vec<f32>>, cuda: bool) -> Self {
        let samples = chunks[0].len();
        let shape = [chunks.len(), samples.max(400)];
        let values = chunks.into_iter().flat_map(|mut chunk| {
            let mean = chunk.iter().sum::<f32>() / samples as f32;
            let variance = chunk.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / samples as f32;
            let divisor = (variance + 1e-7).sqrt();
            chunk.iter_mut().for_each(|x| *x = (*x - mean) / divisor);
            chunk.resize(shape[1], 0.);
            chunk
        });
        let waveform = if cuda {
            let mut buffer = Vec::with_capacity(shape[0] * shape[1]);
            buffer.extend(values.map(f16::from_f32));
            Waveform::Cuda(buffer)
        } else {
            let mut buffer = Vec::with_capacity(shape[0] * shape[1]);
            buffer.extend(values);
            Waveform::Cpu(buffer)
        };
        Self {
            samples,
            shape,
            waveform,
        }
    }
}

pub(super) struct Decoder(Child);

impl Decoder {
    pub(super) fn open(ffmpeg: &Path, file: &Path) -> Result<Self> {
        command(ffmpeg)
            .args(["-nostdin", "-v", "error", "-xerror", "-threads", "1", "-i"])
            .arg(file)
            .args([
                "-map",
                "0:a:0",
                "-ac",
                "1",
                "-ar",
                "24000",
                "-c:a",
                "pcm_f32le",
                "-f",
                "f32le",
                "pipe:1",
            ])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .map(Self)
            .map_err(err)
    }

    pub(super) fn stream(
        mut self,
        resume_at: usize,
        batch_size: usize,
        cuda: bool,
        consume: impl FnOnce(Receiver<Result<Batch>>) -> Result<bool>,
    ) -> Result<bool> {
        let stdout = self
            .0
            .stdout
            .take()
            .ok_or("Cannot open decoded audio pipe")?;
        thread::scope(move |scope| {
            // Own the process inside the scope so it is killed before joining a blocked reader.
            let mut decoder = self;
            let (sender, receiver) = mpsc::sync_channel(1);
            thread::Builder::new()
                .name("resonance-audio-input".into())
                .spawn_scoped(scope, move || {
                    if let Err(error) = produce(stdout, resume_at, batch_size, cuda, |batch| {
                        sender.send(Ok(batch)).is_ok()
                    }) {
                        let _ = sender.send(Err(error));
                    }
                })
                .map_err(err)?;
            let completed = consume(receiver)?;
            if completed && !decoder.0.wait().map_err(err)?.success() {
                return Err("FFmpeg could not decode the complete audio".into());
            }
            Ok(completed)
        })
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn read_pcm(reader: &mut impl Read, buffer: &mut [u8]) -> Result<usize> {
    let mut read = 0;
    while read < buffer.len() {
        match reader.read(&mut buffer[read..]) {
            Ok(0) => break,
            Ok(size) => read += size,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(err(error)),
        }
    }
    if read % 4 != 0 {
        return Err("Invalid decoded audio sample".into());
    }
    Ok(read)
}

fn produce(
    mut reader: impl Read,
    resume_at: usize,
    batch_size: usize,
    cuda: bool,
    mut submit: impl FnMut(Batch) -> bool,
) -> Result<()> {
    let mut bytes = vec![0; CHUNK_SAMPLES * 4];
    for _ in 0..resume_at {
        if read_pcm(&mut reader, &mut bytes)? != bytes.len() {
            return Err("Analysis checkpoint exceeds audio length".into());
        }
    }
    let mut batch = Vec::with_capacity(batch_size);
    for index in resume_at..=MAX_CHUNKS {
        let read = read_pcm(&mut reader, &mut bytes)?;
        if read == 0 {
            break;
        }
        if index == MAX_CHUNKS {
            return Err("Audio analysis supports up to two hours per track".into());
        }
        let tail = read < bytes.len();
        if tail && !batch.is_empty() && !submit(Batch::prepare(std::mem::take(&mut batch), cuda)) {
            return Ok(());
        }
        batch.push(
            bytes[..read]
                .as_chunks::<4>()
                .0
                .iter()
                .copied()
                .map(f32::from_le_bytes)
                .collect(),
        );
        if tail || batch.len() == batch_size {
            let next = std::mem::replace(&mut batch, Vec::with_capacity(batch_size));
            if !submit(Batch::prepare(next, cuda)) || tail {
                return Ok(());
            }
        }
    }
    if !batch.is_empty() {
        submit(Batch::prepare(batch, cuda));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcm(chunks: usize, tail: usize) -> Vec<u8> {
        (0..chunks * CHUNK_SAMPLES + tail)
            .flat_map(|i| ((i % 10) as f32).to_le_bytes())
            .collect()
    }

    #[test]
    fn resumes_on_a_chunk_boundary_and_separates_the_short_tail() {
        let bytes = pcm(4, 16);
        let mut batches = Vec::new();
        produce(bytes.as_slice(), 1, 2, true, |batch| {
            batches.push(batch);
            true
        })
        .unwrap();
        assert_eq!(
            batches.iter().map(|batch| batch.shape).collect::<Vec<_>>(),
            [[2, CHUNK_SAMPLES], [1, CHUNK_SAMPLES], [1, 400]]
        );
        assert_eq!(batches[2].samples, 16);
        let Waveform::Cuda(tail) = &batches[2].waveform else {
            panic!("expected FP16 input");
        };
        assert!(tail[0].to_f32() < 0.0 && tail[9].to_f32() > 0.0);
        assert!(tail[16..].iter().all(|sample| *sample == f16::ZERO));
    }

    #[test]
    fn rejects_invalid_pcm_and_checkpoints_past_the_full_chunks() {
        assert!(produce(&[0, 0, 0][..], 0, 1, false, |_| true).is_err());
        assert!(produce(pcm(1, 5).as_slice(), 2, 1, false, |_| true).is_err());
    }

    #[test]
    fn stops_decoding_when_the_consumer_is_gone() {
        let bytes = pcm(3, 0);
        let mut reader = bytes.as_slice();
        produce(&mut reader, 0, 1, false, |_| false).unwrap();
        assert_eq!(reader.len(), 2 * CHUNK_SAMPLES * 4);
    }
}
