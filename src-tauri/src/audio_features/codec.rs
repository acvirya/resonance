use super::{Result, SECTION_WIDTH};
use half::f16;

#[derive(Clone, Debug)]
pub(crate) struct Section {
    pub(crate) spans: Vec<(u64, u64)>,
    pub(crate) vector: Vec<f32>,
}

impl Section {
    pub(crate) fn samples(&self) -> u64 {
        self.spans.iter().map(|&(start, end)| end - start).sum()
    }
}

#[cfg(any(test, target_os = "windows", target_os = "linux"))]
#[derive(Clone, Copy)]
pub(crate) enum Precision {
    F16,
    #[cfg(test)]
    F32,
}

const MAGIC: &[u8] = b"RSF1";
const MAX_SECTIONS: usize = 4096;
const MAX_SPANS: usize = 24_000;

fn validate_spans(spans: &[(u64, u64)]) -> bool {
    !spans.is_empty()
        && spans.iter().all(|&(a, b)| a < b && b < (1 << 48))
        && spans.windows(2).all(|pair| pair[0].1 <= pair[1].0)
}

#[cfg(any(test, target_os = "windows", target_os = "linux"))]
pub(crate) fn encode(sections: &[Section], precision: Precision) -> Result<Vec<u8>> {
    if sections.is_empty() || sections.len() > MAX_SECTIONS {
        return Err("Invalid section count".into());
    }
    let mut blob = MAGIC.to_vec();
    blob.push(match precision {
        Precision::F16 => 2,
        #[cfg(test)]
        Precision::F32 => 4,
    });
    blob.extend((sections.len() as u32).to_le_bytes());
    let mut total_spans = 0;
    for section in sections {
        total_spans += section.spans.len();
        if total_spans > MAX_SPANS
            || !validate_spans(&section.spans)
            || section.vector.len() != SECTION_WIDTH
            || !section
                .vector
                .iter()
                .all(|x| x.is_finite() && x.abs() <= 1.0)
        {
            return Err("Invalid section data".into());
        }
        blob.extend((section.spans.len() as u32).to_le_bytes());
        for &(start, end) in &section.spans {
            blob.extend(start.to_le_bytes());
            blob.extend(end.to_le_bytes());
        }
        for &value in &section.vector {
            match precision {
                Precision::F16 => blob.extend(f16::from_f32(value).to_le_bytes()),
                #[cfg(test)]
                Precision::F32 => blob.extend(value.to_le_bytes()),
            }
        }
    }
    Ok(blob)
}

fn take<const N: usize>(blob: &mut &[u8]) -> Result<[u8; N]> {
    let (bytes, rest) = blob.split_at_checked(N).ok_or("Truncated section data")?;
    *blob = rest;
    Ok(bytes.try_into().unwrap())
}

pub(crate) fn decode(mut blob: &[u8]) -> Result<Vec<Section>> {
    if take::<4>(&mut blob)? != MAGIC {
        return Err("Invalid section format".into());
    }
    let [width] = take(&mut blob)?;
    if ![2, 4].contains(&width) {
        return Err("Unsupported section precision".into());
    }
    let count = u32::from_le_bytes(take(&mut blob)?) as usize;
    if count == 0
        || count > MAX_SECTIONS
        || blob.len() < count * (20 + SECTION_WIDTH * width as usize)
    {
        return Err("Invalid section count or length".into());
    }
    let mut sections = Vec::with_capacity(count);
    let mut total_spans = 0;
    for _ in 0..count {
        let count = u32::from_le_bytes(take(&mut blob)?) as usize;
        total_spans += count;
        if count == 0 || total_spans > MAX_SPANS || blob.len() < count * 16 {
            return Err("Invalid section intervals".into());
        }
        let mut spans = Vec::with_capacity(count);
        for _ in 0..count {
            spans.push((
                u64::from_le_bytes(take(&mut blob)?),
                u64::from_le_bytes(take(&mut blob)?),
            ));
        }
        if !validate_spans(&spans) {
            return Err("Invalid section intervals".into());
        }
        let mut vector = Vec::with_capacity(SECTION_WIDTH);
        for _ in 0..SECTION_WIDTH {
            let value = if width == 2 {
                f16::from_le_bytes(take(&mut blob)?).to_f32()
            } else {
                f32::from_le_bytes(take(&mut blob)?)
            };
            if !value.is_finite() || value.abs() > 1.0 {
                return Err("Invalid section value".into());
            }
            vector.push(value);
        }
        sections.push(Section { spans, vector });
    }
    if !blob.is_empty() {
        return Err("Extra bytes in section data".into());
    }
    Ok(sections)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_both_formats_and_reject_malformed_input() {
        let sample = Section {
            spans: vec![(0, 120_000), (240_000, 240_001)],
            vector: vec![0.12345; SECTION_WIDTH],
        };
        for precision in [Precision::F16, Precision::F32] {
            let mut blob = encode(std::slice::from_ref(&sample), precision).unwrap();
            let decoded = decode(&blob).unwrap();
            assert_eq!(decoded[0].samples(), 120_001);
            assert!((decoded[0].vector[0] - sample.vector[0]).abs() < 0.0001);
            assert!(decode(&blob[..blob.len() - 1]).is_err());
            blob.push(0);
            assert!(decode(&blob).is_err());
        }
        let mut invalid = sample;
        invalid.vector[0] = f32::NAN;
        assert!(encode(&[invalid], Precision::F16).is_err());
    }
}
