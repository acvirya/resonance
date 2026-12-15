use super::{
    Result, WIDTH,
    codec::{self, Precision, Section},
    store::Output,
    tagging::{
        TrackTags,
        inference::{self, Mood},
    },
};
use half::f16;
use serde::Deserialize;
use std::collections::{BTreeSet, HashMap};

pub(super) const LAYERS: usize = 5;
pub(super) const POOLED: usize = WIDTH * LAYERS;
pub(super) const MAX_CHUNKS: usize = 1_440;

pub(super) struct Chunk {
    pub samples: usize,
    pub pooled: Vec<f32>,
}

impl Chunk {
    pub(super) fn layer(&self, index: usize) -> &[f32] {
        &self.pooled[index * WIDTH..(index + 1) * WIDTH]
    }
}

#[derive(Deserialize)]
pub(super) struct Probes {
    arousal: Linear,
    vocal: Linear,
    genre: Genre,
}

#[derive(Deserialize)]
struct Linear {
    coefficients: Vec<f32>,
    intercept: f32,
}

#[derive(Deserialize)]
pub(super) struct Genre {
    pub(super) labels: Vec<String>,
    center: Vec<f32>,
    weights: Vec<Vec<f32>>,
    bias: Vec<f32>,
}

impl Genre {
    pub(super) fn logits(&self, mut values: Vec<f32>) -> impl Iterator<Item = f32> + '_ {
        for (value, center) in values.iter_mut().zip(&self.center) {
            *value -= center;
        }
        normalize(&mut values, (WIDTH as f32).sqrt());
        self.weights
            .iter()
            .zip(&self.bias)
            .map(move |(weights, bias)| dot(&values, weights) + bias)
    }
}

pub(super) fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn normalize(values: &mut [f32], scale: f32) {
    let multiplier = scale / dot(values, values).sqrt().max(1e-8);
    values.iter_mut().for_each(|n| *n *= multiplier);
}

fn average(
    chunks: impl IntoIterator<Item = impl AsRef<[Chunk]>>,
    index: usize,
    quantize: bool,
) -> Vec<f32> {
    let mut result = vec![0.; WIDTH];
    let mut samples = 0;
    for interval in chunks {
        for chunk in interval.as_ref() {
            samples += chunk.samples;
            for (out, current) in result.iter_mut().zip(chunk.layer(index)) {
                let value = if quantize {
                    f16::from_f32(*current).to_f32()
                } else {
                    *current
                };
                *out += chunk.samples as f32 * value;
            }
        }
    }
    result.iter_mut().for_each(|n| *n /= samples as f32);
    result
}

pub(super) fn vocal_class(triggered: usize, chunks: usize) -> u8 {
    if chunks == 0 {
        0
    } else if triggered * 4 < chunks {
        1
    } else if triggered * 5 > chunks * 2 {
        2
    } else {
        0
    }
}

impl Probes {
    pub fn score(
        &self,
        chunks: &[Chunk],
        mood: Option<&Mood>,
        reuse: bool,
    ) -> Result<(Option<Output>, Option<TrackTags>)> {
        if chunks.is_empty()
            || chunks.len() > MAX_CHUNKS
            || chunks.iter().any(|chunk| {
                chunk.samples == 0
                    || chunk.pooled.len() != POOLED
                    || !chunk.pooled.iter().all(|x| x.is_finite())
            })
            || self.arousal.coefficients.len() != WIDTH
            || self.vocal.coefficients.len() != WIDTH
            || self.genre.center.len() != WIDTH
            || self.genre.labels.len() != 24
            || self.genre.weights.len() != 24
            || self.genre.bias.len() != 24
            || self.genre.weights.iter().any(|w| w.len() != WIDTH)
        {
            return Err("Invalid audio feature inputs".into());
        }
        let tags = mood.map(|mood| inference::score(chunks, &self.genre, mood));
        if reuse {
            return Ok((None, tags));
        }
        let arousal = (dot(&average([chunks], 3, false), &self.arousal.coefficients)
            + self.arousal.intercept)
            .clamp(1., 9.);
        let mut triggered = 0;
        let mut mean = 0.;
        let mut peak = 0.0_f32;
        let samples: usize = chunks.iter().map(|c| c.samples).sum();
        for chunk in chunks {
            let logit = (dot(chunk.layer(1), &self.vocal.coefficients) + self.vocal.intercept)
                .clamp(-60., 60.);
            let probability = 1. / (1. + (-logit).exp());
            triggered += usize::from(probability >= 0.60);
            mean += probability * chunk.samples as f32 / samples as f32;
            peak = peak.max(probability);
        }
        let genre_logits = self
            .genre
            .logits(average([chunks], 0, true))
            .flat_map(f32::to_le_bytes)
            .collect();
        let vocal_summary = serde_json::json!({"triggered":triggered,"chunks":chunks.len(),"mean":mean,"peak":peak}).to_string();
        Ok((
            Some(Output {
                arousal,
                vocal_class: vocal_class(triggered, chunks.len()),
                vocal_summary,
                genre_logits,
                sections: codec::encode(&sections(chunks), Precision::F16)?,
            }),
            tags,
        ))
    }
}

const WEIGHTS: [f32; 3] = [0.25, 0.25, 0.50];

fn embedding(mut layer: impl FnMut(usize) -> Vec<f32>) -> Vec<f32> {
    WEIGHTS
        .iter()
        .enumerate()
        .flat_map(|(index, weight)| {
            let mut values = layer(index + 2);
            normalize(&mut values, weight.sqrt());
            values
        })
        .collect()
}

type Group = Vec<(usize, usize)>;
type Candidate = (f32, usize, usize, usize);

fn split_unique(sim: impl Fn(usize, usize) -> f32, from: usize, to: usize) -> Vec<Group> {
    let mut candidates = Vec::new();
    for boundary in from + 2..=to.saturating_sub(2) {
        let before = boundary - 2;
        let within = sim(before, before + 1).min(sim(boundary, boundary + 1));
        let across = (sim(before, boundary)
            + sim(before, boundary + 1)
            + sim(before + 1, boundary)
            + sim(before + 1, boundary + 1))
            / 4.;
        if within - across >= 0.04 {
            candidates.push((within - across, boundary));
        }
    }
    candidates.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut cuts = BTreeSet::from([from, to]);
    for (_, boundary) in candidates {
        if !cuts.range(boundary - 1..=boundary + 1).any(|_| true) {
            cuts.insert(boundary);
        }
    }
    let cuts: Vec<_> = cuts.into_iter().collect();
    cuts.windows(2).map(|p| vec![(p[0], p[1])]).collect()
}

fn repeats(sim: impl Fn(usize, usize) -> f32, chunks: &[Chunk]) -> Vec<Group> {
    const MIN: usize = 3;
    const MAX: usize = 8;
    let n = chunks.len();
    let medians: Vec<_> = (0..n)
        .map(|a| {
            let mut row: Vec<_> = (0..n)
                .filter(|&b| a.abs_diff(b) > 1)
                .map(|b| sim(a, b))
                .collect();
            if row.is_empty() {
                return sim(a, a);
            }
            let even = row.len() % 2 == 0;
            let middle = row.len() / 2;
            let (before, median, _) = row.select_nth_unstable_by(middle, f32::total_cmp);
            if even {
                (*median + before.iter().copied().fold(f32::NEG_INFINITY, f32::max)) / 2.
            } else {
                *median
            }
        })
        .collect();
    let mut pairs = Vec::<Candidate>::new();
    for lag in MIN..=n.saturating_sub(MIN) {
        let mut sums = vec![[0.0_f64; 3]];
        for left in 0..n - lag {
            let right = left + lag;
            let value = sim(left, right);
            let neighbors = [
                left.checked_sub(1).map(|x| sim(x, right)),
                right.checked_sub(1).map(|x| sim(left, x)),
                (left + 1 < n).then(|| sim(left + 1, right)),
                (right + 1 < n).then(|| sim(left, right + 1)),
            ];
            let local =
                neighbors.iter().flatten().sum::<f32>() / neighbors.iter().flatten().count() as f32;
            let weight = chunks[left].samples.min(chunks[right].samples) as f64;
            let last = sums.last().unwrap();
            sums.push([
                last[0] + weight,
                last[1] + weight * f64::from(value - medians[left].max(medians[right])),
                last[2] + weight * f64::from(value - local),
            ]);
        }
        for width in MIN..=MAX.min(lag).min(n - lag) {
            for start in 0..sums.len() - width {
                let a = sums[start];
                let b = sums[start + width];
                let contrast = (b[1] - a[1]) / (b[0] - a[0]);
                if contrast >= 0.015 && (b[2] - a[2]) / (b[0] - a[0]) >= 0.006 {
                    pairs.push((
                        contrast as f32 * (width as f32).sqrt(),
                        width,
                        start,
                        start + lag,
                    ));
                }
            }
        }
    }
    pairs.sort_unstable_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then(b.1.cmp(&a.1))
            .then(a.2.cmp(&b.2))
            .then(a.3.cmp(&b.3))
    });
    let mut partners: HashMap<_, Vec<_>> = HashMap::new();
    for &(priority, width, left, right) in &pairs {
        partners
            .entry((width, left))
            .or_default()
            .push((right, priority));
        partners
            .entry((width, right))
            .or_default()
            .push((left, priority));
    }
    for list in partners.values_mut() {
        list.sort_unstable_by_key(|item| item.0);
    }
    let mut occupied = vec![false; n];
    let mut groups = Vec::new();
    for (_, width, left, right) in pairs {
        if occupied[left..left + width].contains(&true)
            || occupied[right..right + width].contains(&true)
        {
            continue;
        }
        occupied[left..left + width].fill(true);
        occupied[right..right + width].fill(true);
        let mut starts = vec![left, right];
        let mut common = partners[&(width, left)].clone();
        let right_partners = &partners[&(width, right)];
        intersect(&mut common, right_partners);
        while let Some((index, &(start, _))) = common
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
        {
            common.swap_remove(index);
            if occupied[start..start + width].contains(&true) {
                continue;
            }
            occupied[start..start + width].fill(true);
            starts.push(start);
            intersect(&mut common, &partners[&(width, start)]);
        }
        starts.sort_unstable();
        groups.push(
            starts
                .into_iter()
                .map(|start| (start, start + width))
                .collect(),
        );
    }
    let mut offset = 0;
    while offset < n {
        if occupied[offset] {
            offset += 1;
            continue;
        }
        let stop = occupied[offset..]
            .iter()
            .position(|&used| used)
            .map_or(n, |index| offset + index);
        groups.extend(split_unique(&sim, offset, stop));
        offset = stop;
    }
    groups
}

fn intersect(common: &mut Vec<(usize, f32)>, partners: &[(usize, f32)]) {
    common.retain_mut(|(item, priority)| {
        if let Ok(index) = partners.binary_search_by_key(item, |pair| pair.0) {
            *priority = priority.min(partners[index].1);
            true
        } else {
            false
        }
    });
}

fn sections(chunks: &[Chunk]) -> Vec<Section> {
    let vectors: Vec<_> = chunks
        .iter()
        .map(|chunk| embedding(|index| chunk.layer(index).to_vec()))
        .collect();
    let mut similarity = vec![0.; chunks.len() * chunks.len()];
    let n = chunks.len();
    for i in 0..n {
        for j in i..n {
            let value = dot(&vectors[i], &vectors[j]).clamp(-1., 1.);
            similarity[i * n + j] = value;
            similarity[j * n + i] = value;
        }
    }
    drop(vectors);
    let edges: Vec<_> = std::iter::once(0)
        .chain(chunks.iter().scan(0, |end, c| {
            *end += c.samples as u64;
            Some(*end)
        }))
        .collect();
    let mut groups: Vec<_> = repeats(|a, b| similarity[a * n + b], chunks)
        .into_iter()
        .map(|group| {
            let duration: u64 = group.iter().map(|&(a, b)| edges[b] - edges[a]).sum();
            (duration, group)
        })
        .collect();
    groups.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.1[0].cmp(&b.1[0])));
    let mut covered = 0;
    let mut last = 0;
    groups
        .into_iter()
        .take_while(|(duration, _)| {
            if covered * 5 >= edges[n] * 3 && *duration != last {
                return false;
            }
            covered += duration;
            last = *duration;
            true
        })
        .map(|(_, group)| Section {
            vector: embedding(|index| {
                average(group.iter().map(|&(a, b)| &chunks[a..b]), index, false)
            }),
            spans: group.iter().map(|&(a, b)| (edges[a], edges[b])).collect(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vocal_threshold_boundaries() {
        assert_eq!(
            [
                vocal_class(0, 0),
                vocal_class(24, 100),
                vocal_class(25, 100),
                vocal_class(40, 100),
                vocal_class(41, 100)
            ],
            [0, 1, 0, 0, 2]
        );
    }
    #[test]
    fn recurring_sections_keep_intervals_and_actual_tail() {
        let chunks: Vec<_> = [0, 1, 2, 3, 4, 0, 1, 2, 5]
            .into_iter()
            .enumerate()
            .map(|(i, n)| {
                let mut pooled = vec![0.; POOLED];
                for l in 0..LAYERS {
                    pooled[l * WIDTH + n] = 1.;
                }
                Chunk {
                    samples: if i == 8 { 250 } else { 120_000 },
                    pooled,
                }
            })
            .collect();
        let result = sections(&chunks);
        assert_eq!(result[0].spans, vec![(0, 480_000), (600_000, 960_250)]);
        assert!((dot(&result[0].vector, &result[0].vector) - 1.).abs() < 1e-5);
        assert_eq!(sections(&chunks[8..])[0].spans, vec![(0, 250)]);
    }
}
