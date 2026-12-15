use serde::{Deserialize, Serialize};

pub(super) const VERSION: &str = "mert95m-chunk-coverage-v1";

#[derive(Debug, Default, Deserialize, PartialEq, Serialize)]
pub(crate) struct TrackTags {
    pub genres: Vec<Tag>,
    pub moods: Vec<Tag>,
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct Tag {
    pub label: String,
    pub tier: Tier,
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Tier {
    Primary,
    Secondary,
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub(super) mod inference {
    use super::{Tag, Tier, TrackTags};
    use crate::audio_features::{
        Result, WIDTH,
        analysis::{Chunk, Genre, dot},
    };
    use half::f16;
    use serde::Deserialize;

    const MOOD_LABELS: [&str; 6] = [
        "Happy",
        "Calm",
        "Uplifting",
        "Dark",
        "Melancholic",
        "Energetic",
    ];

    #[derive(Deserialize)]
    pub(in crate::audio_features) struct Mood {
        labels: Vec<String>,
        center: Vec<f32>,
        scale: Vec<f32>,
        weights: Vec<Vec<f32>>,
        bias: Vec<f32>,
    }

    impl Mood {
        pub(in crate::audio_features) fn validate(&self) -> Result<()> {
            if self.labels != MOOD_LABELS
                || self.center.len() != WIDTH
                || self.scale.len() != WIDTH
                || self.weights.len() != MOOD_LABELS.len()
                || self.bias.len() != MOOD_LABELS.len()
                || self.weights.iter().any(|row| row.len() != WIDTH)
                || !self.scale.iter().all(|x| x.is_finite() && *x > 0.)
                || !self
                    .center
                    .iter()
                    .chain(&self.bias)
                    .chain(self.weights.iter().flatten())
                    .all(|x| x.is_finite())
            {
                return Err("Invalid MERT mood probe".into());
            }
            Ok(())
        }

        fn logits(&self, values: &[f32]) -> impl Iterator<Item = f32> + '_ {
            let input: Vec<_> = values
                .iter()
                .zip(&self.center)
                .zip(&self.scale)
                .map(|((&value, &center), &scale)| (f16::from_f32(value).to_f32() - center) / scale)
                .collect();
            self.weights
                .iter()
                .zip(&self.bias)
                .map(move |(weights, bias)| dot(&input, weights) + bias)
        }
    }

    fn record(active: &mut [usize], logits: impl Iterator<Item = f32>, samples: usize) {
        for (count, logit) in active.iter_mut().zip(logits) {
            if 1. / (1. + (-logit).exp()) >= 0.40 {
                *count += samples;
            }
        }
    }

    fn classify(labels: &[String], active: &[usize], total: usize) -> Vec<Tag> {
        let mut tags: Vec<_> = labels
            .iter()
            .zip(active)
            .filter_map(|(label, &samples)| {
                let tier = if samples * 10 >= total * 7 {
                    Tier::Primary
                } else if samples * 10 >= total * 3 {
                    Tier::Secondary
                } else {
                    return None;
                };
                Some((
                    samples,
                    Tag {
                        label: label.clone(),
                        tier,
                    },
                ))
            })
            .collect();
        tags.sort_by_key(|(samples, _)| std::cmp::Reverse(*samples));
        tags.into_iter().map(|(_, tag)| tag).collect()
    }

    pub(in crate::audio_features) fn score(
        chunks: &[Chunk],
        genre: &Genre,
        mood: &Mood,
    ) -> TrackTags {
        let mut genres = [0; 24];
        let mut moods = [0; MOOD_LABELS.len()];
        let mut total = 0;
        for chunk in chunks {
            let genre_input = chunk
                .layer(0)
                .iter()
                .map(|&x| f16::from_f32(x).to_f32())
                .collect();
            record(&mut genres, genre.logits(genre_input), chunk.samples);
            record(&mut moods, mood.logits(chunk.layer(1)), chunk.samples);
            total += chunk.samples;
        }
        TrackTags {
            genres: classify(&genre.labels, &genres, total),
            moods: classify(&mood.labels, &moods, total),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn duration_boundaries_are_inclusive_and_tags_are_independent() {
            let labels = [
                "Primary",
                "Secondary",
                "Below",
                "Also primary",
                "Also secondary",
            ]
            .map(String::from);
            let tags = classify(&labels, &[70, 30, 29, 100, 69], 100);
            assert_eq!(
                tags.iter()
                    .map(|tag| tag.label.as_str())
                    .collect::<Vec<_>>(),
                ["Also primary", "Primary", "Also secondary", "Secondary"]
            );
            assert_eq!(
                tags.into_iter().map(|tag| tag.tier).collect::<Vec<_>>(),
                [
                    Tier::Primary,
                    Tier::Primary,
                    Tier::Secondary,
                    Tier::Secondary
                ]
            );
        }

        #[test]
        fn counts_only_decoded_samples_when_the_final_chunk_is_short() {
            let labels = [String::from("Tail only"), String::from("Full chunk")];
            let mut active = [0; 2];
            record(&mut active, [-0.406, -0.405].into_iter(), 120_000);
            record(&mut active, [0., -1.].into_iter(), 17);
            assert_eq!(active, [17, 120_000]);
            let tags = classify(&labels, &active, 120_017);
            assert_eq!(
                tags,
                [Tag {
                    label: String::from("Full chunk"),
                    tier: Tier::Primary
                }]
            );
            assert!(classify(&labels, &[0, 0], 120_017).is_empty());
        }
    }
}
