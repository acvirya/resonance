use super::{Artist, ArtistRole, Proposal, Source};
use crate::models::validate_youtube_id;
use reqwest::Url;
use std::collections::BTreeSet;

pub(super) fn video_id(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let id = match url.host_str()? {
        "www.youtube.com" | "music.youtube.com" | "m.youtube.com" | "youtube.com"
            if url.path() == "/watch" =>
        {
            let mut ids = url.query_pairs().filter(|(key, _)| key == "v");
            let id = ids.next()?.1;
            if ids.next().is_some() {
                return None;
            }
            id.into_owned()
        }
        "www.youtube.com" | "music.youtube.com" | "m.youtube.com" | "youtube.com" => {
            let (kind, id) = url.path().trim_start_matches('/').split_once('/')?;
            if !matches!(kind, "shorts" | "live" | "embed") {
                return None;
            }
            id.to_owned()
        }
        "youtu.be" => url.path().strip_prefix('/')?.to_owned(),
        _ => return None,
    };
    validate_youtube_id(&id).ok()?;
    Some(id)
}

pub(super) fn relation(source: &Source, target: &str) -> &'static str {
    match video_id(&source.url).as_deref() {
        Some(id) if id == target => "targetVideo",
        Some(_) => "differentVideo",
        None => "unverified",
    }
}

fn words(text: &str) -> String {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn contains_phrase(text: &str, phrase: &str) -> bool {
    let phrase = words(phrase);
    !phrase.is_empty() && format!(" {} ", words(text)).contains(&format!(" {phrase} "))
}

// Terms and associated values must occur on the same credit or release line.
fn labels(text: &str) -> impl Iterator<Item = (String, &str)> {
    text.lines()
        .flat_map(|line| line.split(". "))
        .filter_map(|line| {
            let (label, value) = line.split_once([':', '：'])?;
            Some((words(label), value.trim()))
        })
}

fn names(value: &str) -> impl Iterator<Item = &str> {
    value
        .split([',', '、', '，', '/', '&', ';'])
        .flat_map(|part| part.split(" and "))
        .map(str::trim)
        .filter(|part| !part.is_empty())
}

fn matches_name(credit: &str, name: &str) -> bool {
    let credit = words(credit);
    !credit.is_empty() && credit == words(name)
}

fn names_in_bill(title: &str) -> impl Iterator<Item = &str> {
    title
        .split_once(" - ")
        .map(|(_, bill)| bill)
        .into_iter()
        .flat_map(|bill| bill.split(['(', '[', '【']).next())
        // Split collaboration separators without treating letters within a name as separators.
        .flat_map(|bill| bill.split(" x "))
        .flat_map(|bill| bill.split(" X "))
        .flat_map(|bill| bill.split('×'))
        .flat_map(names)
}

fn is_billed(title: &str, credits: &str, name: &str) -> bool {
    names_in_bill(title).any(|part| {
        let part = words(part);
        if part.is_empty() {
            return false;
        }
        let prefix = format!("{part} ");
        let mut matches = names(credits).filter(|credit| {
            let credit = words(credit);
            credit == part || credit.starts_with(&prefix)
        });
        matches
            .next()
            .is_some_and(|credit| matches_name(credit, name))
            && matches.next().is_none()
    })
}

fn is_lead(label: &str, value: &str, title: &str, name: &str) -> bool {
    match label {
        "lead vocal" | "lead vocals" | "main vocal" | "main vocals" | "co lead vocals"
        | "featured vocals" => true,
        "vocals" | "vocal" | "vocalist" | "vocalists" | "歌唱" | "ボーカル" | "演唱" => {
            is_billed(title, value, name)
                || (!value.ends_with(['…', ',', '、', '，', '&'])
                    && !value.ends_with("...")
                    && names(value).count() == 1)
        }
        _ => false,
    }
}

fn supports_artist(source: &Source, artist: &Artist) -> bool {
    labels(&source.text).any(|(label, value)| {
        if !names(value).any(|credit| matches_name(credit, &artist.name)) {
            return false;
        }
        match artist.role {
            ArtistRole::Vocal => is_lead(&label, value, &source.title, &artist.name),
            ArtistRole::Credited => matches!(
                label.as_str(),
                "official artist" | "recording artist" | "release artist" | "main artist"
            ),
            ArtistRole::Instrumental => matches!(
                label.as_str(),
                "instrumental performer"
                    | "instrumental performers"
                    | "piano"
                    | "guitar"
                    | "violin"
                    | "bass"
                    | "drums"
                    | "keyboards"
            ),
        }
    })
}

fn explicitly_labeled(source: &Source, value: &str, allowed_labels: &[&str]) -> bool {
    labels(&source.text).any(|(label, credit)| {
        allowed_labels.contains(&label.as_str()) && contains_phrase(credit, value)
    })
}

pub(super) fn validate(proposal: &mut Proposal, target: &str) {
    let mut uncertain: BTreeSet<_> = proposal
        .uncertain_fields
        .take()
        .unwrap_or_default()
        .into_iter()
        .collect();
    let mut exact = BTreeSet::new();
    let mut other = BTreeSet::new();
    for source in &proposal.sources {
        match relation(source, target) {
            "targetVideo" => {
                exact.insert(source.id);
            }
            "differentVideo" => {
                other.insert(source.id);
            }
            _ => {}
        }
    }
    let mut recording_conflict = exact.is_empty();
    if exact.is_empty() && proposal.fields.title.is_some() {
        uncertain.insert("title".into());
    }
    for (key, ids) in &mut proposal.evidence {
        if ids.iter().any(|id| other.contains(id)) {
            uncertain.insert(key.clone());
            recording_conflict = true;
        }
        let original_count = ids.len();
        // Without an exact video, a web page can suggest a title for review.
        ids.retain(|id| {
            exact.contains(id)
                || (key == "title"
                    && exact.is_empty()
                    && proposal.sources.iter().any(|s| s.id == *id)
                    && !other.contains(id))
        });
        if ids.len() != original_count {
            uncertain.insert(key.clone());
        }
    }
    let supports = |key: &str, predicate: &dyn Fn(&Source) -> bool| {
        proposal.evidence.get(key).is_some_and(|ids| {
            proposal
                .sources
                .iter()
                .any(|source| ids.contains(&source.id) && predicate(source))
        })
    };
    let before = serde_json::to_value(&proposal.fields).expect("metadata fields serialize");
    let fields = &mut proposal.fields;
    fields.is_cover = fields
        .is_cover
        .take()
        .filter(|_| supports("isCover", &|_| true));
    fields.is_instrumental = fields
        .is_instrumental
        .take()
        .filter(|_| supports("isInstrumental", &|_| true));
    fields.title = fields.title.take().filter(|value| {
        supports("title", &|s| {
            contains_phrase(&s.title, value) || contains_phrase(&s.text, value)
        })
    });
    fields.alternative_titles.retain(|value| {
        supports("alternativeTitles", &|s| {
            contains_phrase(&s.title, value)
                || explicitly_labeled(
                    s,
                    value,
                    &[
                        "alternative title",
                        "english title",
                        "romanized title",
                        "also known as",
                    ],
                )
        })
    });
    fields.version_label = fields.version_label.take().filter(|value| {
        supports("versionLabel", &|s| {
            contains_phrase(&s.title, value)
                || explicitly_labeled(s, value, &["version", "version label"])
        })
    });
    if let Some(artists) = &mut fields.artists {
        artists.retain_mut(|artist| {
            if fields.is_instrumental == Some(true) && matches!(artist.role, ArtistRole::Vocal) {
                return false;
            }
            let supported = supports("artists", &|s| supports_artist(s, artist));
            if supported {
                artist.aliases.retain(|alias| {
                    supports("artists", &|s| {
                        contains_phrase(&s.title, alias) || contains_phrase(&s.text, alias)
                    })
                });
            }
            supported
        });
        if artists.is_empty() {
            fields.artists = None;
        }
    }
    if fields.is_instrumental != Some(true)
        && proposal.sources.iter().any(|source| {
            exact.contains(&source.id)
                && labels(&source.text).any(|(label, value)| {
                    names(value).any(|name| {
                        is_lead(&label, value, &source.title, name)
                            && !fields.artists.iter().flatten().any(|artist| {
                                matches!(artist.role, ArtistRole::Vocal)
                                    && matches_name(name, &artist.name)
                            })
                    })
                })
        })
    {
        uncertain.insert("artists".into());
    }
    if let Some(groups) = &mut fields.artist_groups {
        groups.retain(|value| {
            supports("artistGroups", &|s| {
                explicitly_labeled(
                    s,
                    value,
                    &["group", "artist group", "unit", "performing group"],
                )
            })
        });
        if groups.is_empty() {
            fields.artist_groups = None;
        }
    }
    fields.album = fields.album.take().filter(|value| {
        supports("album", &|s| {
            explicitly_labeled(s, value, &["album", "single", "release title"])
        })
    });
    fields.alternative_album_titles.retain(|value| {
        supports("alternativeAlbumTitles", &|s| {
            explicitly_labeled(
                s,
                value,
                &[
                    "alternative album title",
                    "english album title",
                    "romanized album title",
                ],
            )
        })
    });
    fields.release_year = fields.release_year.take().filter(|year| {
        let year_text = year.to_string();
        (1877..=2100).contains(year)
            && supports("releaseYear", &|s| {
                s.text
                    .lines()
                    .flat_map(|line| line.split(". "))
                    .any(|line| {
                        super::providers::has_release(&line.to_lowercase())
                            && line
                                .split(|c: char| !c.is_ascii_digit())
                                .any(|number| number == year_text)
                    })
            })
    });

    let after = serde_json::to_value(fields).expect("metadata fields serialize");
    if let Some(fields) = after.as_object() {
        for (key, value) in fields {
            if before[key] != *value {
                uncertain.insert(key.clone());
            }
        }
    }
    proposal.evidence.retain(|key, ids| {
        !ids.is_empty()
            && after.get(key).is_some_and(|value| {
                !value.is_null() && !value.as_array().is_some_and(Vec::is_empty)
            })
    });
    proposal.uncertain |= recording_conflict;
    proposal.uncertain_fields = Some(uncertain.into_iter().collect());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_only_unambiguous_youtube_video_links() {
        let id = "abcdefghijk";
        for url in [
            "https://youtu.be/abcdefghijk?si=x",
            "https://music.youtube.com/watch?v=abcdefghijk&list=someplaylist",
            "https://www.youtube.com/shorts/abcdefghijk",
        ] {
            assert_eq!(video_id(url).as_deref(), Some(id), "{url}");
        }
        for url in [
            "https://example.org/watch?v=abcdefghijk",
            "https://www.youtube.com/watch?v=abcdefghijk&v=lmnopqrstuv",
            "https://www.youtube.com/watch?v=not-valid",
        ] {
            assert_eq!(video_id(url), None, "{url}");
        }
    }

    #[test]
    fn generic_vocals_require_unambiguous_billing_or_a_complete_single_credit() {
        assert!(is_lead("vocals", "Singer.", "Track", "Singer"));
        assert!(!is_lead("vocals", "Singer...", "Track", "Singer"));
        assert!(!is_lead("vocals", "Singer, Helper", "Track", "Singer"));
        assert!(!is_lead(
            "vocals",
            "Singer Main, Singer Other",
            "Track - Singer",
            "Singer Main"
        ));
        assert!(is_lead("lead vocals", "Singer, Helper", "Track", "Singer"));
        assert!(!is_lead(
            "backing vocals",
            "Singer",
            "Track - Singer",
            "Singer"
        ));
    }
}
