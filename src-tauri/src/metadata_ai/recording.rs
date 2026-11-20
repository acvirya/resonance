use super::{Artist, ArtistRole, Proposal, Source, provenance::Field};
use crate::models::validate_youtube_id;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy)]
pub(super) struct Target<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub artist: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Relation {
    TargetVideo,
    LinkedRelease,
    ReleaseCandidate,
    Unverified,
    DifferentVideo,
}

impl Relation {
    pub(super) fn confirms_recording(self) -> bool {
        matches!(self, Self::TargetVideo | Self::LinkedRelease)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Relationship {
    ExactRecording,
    SameWorkDifferentRecording,
    DifferentWork,
    Unknown,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct SourceMatch {
    pub relationship: Relationship,
    pub(super) relation: Relation,
}

impl SourceMatch {
    pub(super) fn is_release_candidate(self) -> bool {
        self.relation == Relation::ReleaseCandidate && self.relationship == Relationship::Unknown
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Assessment {
    pub matched: bool,
    pub sources: BTreeMap<u32, SourceMatch>,
}

pub(super) fn assess(sources: &[Source], target: Target<'_>) -> Assessment {
    let classified: Vec<_> = sources
        .iter()
        .map(|source| (source, relation(source, target)))
        .collect();
    let work_ids: BTreeSet<_> = classified
        .iter()
        .filter(|(_, relation)| relation.confirms_recording())
        .flat_map(|(source, _)| work_ids(source))
        .collect();
    let sources: BTreeMap<_, _> = classified
        .into_iter()
        .map(|(source, relation)| {
            let ids = self::work_ids(source);
            let relationship = if relation.confirms_recording() {
                Relationship::ExactRecording
            } else if work_ids.len() == 1 && ids.len() == 1 && work_ids.is_disjoint(&ids) {
                Relationship::DifferentWork
            } else if (version_conflicts(source, target.title)
                || (relation == Relation::DifferentVideo
                    && different_version(target.title, &source.title)))
                && (same_work_title(source, target) || !work_ids.is_disjoint(&ids))
            {
                Relationship::SameWorkDifferentRecording
            } else {
                Relationship::Unknown
            };
            (
                source.id,
                SourceMatch {
                    relationship,
                    relation,
                },
            )
        })
        .collect();
    Assessment {
        matched: sources
            .values()
            .any(|source| source.relationship == Relationship::ExactRecording),
        sources,
    }
}

fn work_ids(source: &Source) -> BTreeSet<String> {
    labels(&source.text)
        .filter(|(label, _)| label == "iswc")
        .filter_map(|(_, value)| {
            let id: String = value.chars().filter(char::is_ascii_alphanumeric).collect();
            (id.len() == 11
                && id.starts_with(['T', 't'])
                && id.as_bytes()[1..].iter().all(u8::is_ascii_digit))
            .then(|| id.to_ascii_uppercase())
        })
        .collect()
}

// This comparison identifies alternate versions for context only. It cannot approve credits.
fn same_work_title(source: &Source, target: Target<'_>) -> bool {
    let core = |title: &str| {
        let title = without_video_suffix(page_title(title));
        words(
            title
                .split(['(', '（', '['])
                .next()
                .unwrap_or(title)
                .split(" - ")
                .next()
                .unwrap_or(title)
                .split(" – ")
                .next()
                .unwrap_or(title),
        )
    };
    let title = core(target.title);
    !title.is_empty() && title == core(&source.title)
}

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
        "www.youtube.com"
        | "music.youtube.com"
        | "m.youtube.com"
        | "youtube.com"
        | "www.youtube-nocookie.com"
        | "youtube-nocookie.com" => {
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

fn youtube_host(host: &str) -> bool {
    host == "youtu.be"
        || host == "youtube.com"
        || host.ends_with(".youtube.com")
        || host == "youtube-nocookie.com"
        || host.ends_with(".youtube-nocookie.com")
}

fn release_page(source: &Source) -> bool {
    Url::parse(&source.url).is_ok_and(|url| {
        url.host_str().is_some_and(|host| !youtube_host(host))
            && url.path_segments().is_some_and(|mut parts| {
                parts.any(|part| {
                    !part.is_empty()
                        && !matches!(part, "en" | "ja" | "music" | "releases" | "discography")
                })
            })
    })
}

fn video_links(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| {
        c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '(' | ')' | '[' | ']')
    })
    .filter(|part| part.starts_with("https://") || part.starts_with("http://"))
    .filter_map(|url| video_id(url.trim_end_matches(['.', ',', ';'])))
}

pub(super) fn relation(source: &Source, target: Target<'_>) -> Relation {
    if let Some(id) = video_id(&source.url) {
        return if id == target.id {
            Relation::TargetVideo
        } else {
            Relation::DifferentVideo
        };
    }
    if !release_page(source) {
        return Relation::Unverified;
    }
    let mut matching_link = false;
    let mut other_link = false;
    for line in source.text.lines() {
        let mut ids = video_links(line).peekable();
        let Some(first) = ids.next() else { continue };
        if ids.peek().is_none()
            && line.split_once("](").is_some_and(|(caption, _)| {
                let caption = caption.rsplit('[').next().unwrap_or(caption);
                ["concert", "teaser", "behind the scenes"]
                    .iter()
                    .any(|label| contains_phrase(caption, label))
            })
        {
            continue;
        }
        for id in std::iter::once(first).chain(ids) {
            matching_link |= id == target.id;
            other_link |= id != target.id;
        }
    }
    if other_link || version_conflicts(source, target.title) {
        return Relation::Unverified;
    }
    if matching_link && !target.title.is_empty() {
        return Relation::LinkedRelease;
    }
    if (matches_title(source, target) || lists_track(source, target.title))
        && target.artist.is_some_and(|artist| {
            contains_phrase(&source.title, artist) || contains_phrase(&source.text, artist)
        })
    {
        return Relation::ReleaseCandidate;
    }
    Relation::Unverified
}

fn lists_track(source: &Source, title: &str) -> bool {
    let title = words(without_video_suffix(title));
    !title.is_empty()
        && source.text.lines().any(|line| {
            let line = line.trim().trim_start_matches(['-', '*', ' ']);
            let digits = line.bytes().take_while(u8::is_ascii_digit).count();
            digits > 0
                && line[digits..]
                    .strip_prefix(['.', ')', '．', '、'])
                    .is_some_and(|track| words(track) == title)
        })
}

pub(super) fn release_priority(source: &Source, target: Target<'_>) -> Option<u8> {
    if !release_page(source) || version_conflicts(source, target.title) {
        return None;
    }
    match relation(source, target) {
        Relation::LinkedRelease => Some(0),
        Relation::ReleaseCandidate => Some(1),
        _ if matches_title(source, target) => Some(2),
        _ if target
            .artist
            .is_some_and(|artist| contains_phrase(&source.title, artist))
            && contains_phrase(&source.title, without_video_suffix(target.title)) =>
        {
            Some(3)
        }
        _ => None,
    }
}

fn version_conflicts(source: &Source, title: &str) -> bool {
    std::iter::once(source.title.as_str())
        .chain(source.text.lines().filter(|line| line.starts_with("# ")))
        .any(|heading| different_version(page_title(heading), title))
}

fn different_version(heading: &str, title: &str) -> bool {
    !title.is_empty()
        && [
            "midnight ver",
            "cover",
            "acoustic",
            "live ver",
            "instrumental",
            "remix",
            "english ver",
            "japanese ver",
            "solo ver",
            "tv size",
            "feat",
            "duet",
        ]
        .into_iter()
        .any(|marker| !contains_phrase(title, marker) && contains_phrase(heading, marker))
}

fn page_title(heading: &str) -> &str {
    heading.split(" | ").next().unwrap_or(heading).trim()
}

pub(super) fn without_video_suffix(title: &str) -> &str {
    [
        "(official music video)",
        "(official video)",
        "(music video)",
        "[official video]",
    ]
    .into_iter()
    .find(|suffix| title.to_ascii_lowercase().ends_with(suffix))
    .map_or(title, |suffix| {
        title[..title.len() - suffix.len()].trim_end()
    })
}

fn matches_title(source: &Source, target: Target<'_>) -> bool {
    let title = words(without_video_suffix(target.title));
    if title.is_empty() {
        return false;
    }
    let artist = target.artist.map(words).filter(|artist| !artist.is_empty());
    let base = artist
        .as_ref()
        .and_then(|artist| {
            title
                .strip_prefix(&format!("{artist} "))
                .or_else(|| title.strip_suffix(&format!(" {artist}")))
        })
        .unwrap_or(&title);
    let matches = |heading: &str| {
        let heading = words(without_video_suffix(page_title(heading)));
        heading == title
            || heading == base
            || artist.as_ref().is_some_and(|artist| {
                heading == format!("{artist} {base}") || heading == format!("{base} {artist}")
            })
    };
    headings(source).any(matches)
}

pub(super) fn words(text: &str) -> String {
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

fn label_text(value: &str) -> Cow<'_, str> {
    if !value.contains("](") {
        return Cow::Borrowed(value);
    }
    let mut plain = String::new();
    let mut rest = value;
    while let Some((before, link)) = rest.split_once('[') {
        let Some((label, destination)) = link.split_once("](") else {
            break;
        };
        let Some((_, after)) = destination.split_once(')') else {
            break;
        };
        plain.push_str(before);
        plain.push_str(label);
        rest = after;
    }
    plain.push_str(rest);
    Cow::Owned(plain)
}

fn credit_segments(line: &str) -> impl Iterator<Item = &str> {
    let mut remaining = Some(line);
    std::iter::from_fn(move || {
        let line = remaining.take()?;
        for (end, _) in line.match_indices(". ") {
            let word = line[..end]
                .rsplit(|ch: char| !ch.is_ascii_alphabetic())
                .next()
                .unwrap_or_default();
            if ["feat", "ft", "ver", "vol", "mr", "ms", "dr"]
                .into_iter()
                .any(|short| word.eq_ignore_ascii_case(short))
                || word.len() == 1
            {
                continue;
            }
            remaining = Some(&line[end + 2..]);
            return Some(&line[..end]);
        }
        Some(line)
    })
}

// Terms and associated values must occur on the same credit or release line.
fn labels(text: &str) -> impl Iterator<Item = (String, Cow<'_, str>)> {
    text.lines().flat_map(credit_segments).filter_map(|line| {
        let line = line.trim_start_matches([' ', '*', '-', '#']);
        if let Some(row) = line.strip_prefix('|') {
            let (label, rest) = row.split_once('|')?;
            let value = rest.split('|').next()?.trim();
            return Some((words(label), label_text(value)));
        }
        if let Some((label, value)) = line.split_once([':', '：']) {
            // A colon in a Markdown link is not a credit separator.
            if !label.contains("](") {
                return Some((words(label), label_text(value.trim_matches([' ', '*']))));
            }
        }
        if let Some((label, value)) = line.split_once(char::is_whitespace)
            && matches!(label, "歌唱" | "演唱" | "主唱" | "ボーカル" | "보컬" | "歌")
        {
            return Some((words(label), label_text(value.trim())));
        }
        let lower = line.to_ascii_lowercase();
        let prefix = [
            "it is sung by ",
            "the song is sung by ",
            "this song is sung by ",
            "sung by ",
            "lead vocals by ",
            "lead vocals are by ",
            "the vocalists are ",
            "vocalists are ",
        ]
        .into_iter()
        .find(|prefix| lower.starts_with(prefix))?;
        Some((
            "lead vocals".into(),
            label_text(line[prefix.len()..].trim()),
        ))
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
    match vocal_label(label) {
        "lead vocal" | "lead vocals" | "main vocal" | "main vocals" | "co lead vocals"
        | "featured vocals" | "主唱" => true,
        "vocals" | "vocal" | "vocalist" | "vocalists" | "歌唱" | "ボーカル" | "演唱" | "보컬" => {
            is_billed(title, value, name)
                || (!value.ends_with(['…', ',', '、', '，', '&'])
                    && !value.ends_with("...")
                    && names(value).count() == 1)
        }
        _ => false,
    }
}

fn vocal_label(label: &str) -> &str {
    const GENERIC: [&str; 11] = [
        "vocals",
        "vocal",
        "vocalist",
        "vocalists",
        "歌唱",
        "ボーカル",
        "演唱",
        "보컬",
        "歌",
        "歌声",
        "歌手",
    ];
    // A combined credit can be a vocal credit, such as “Vocal・Chorus・Mix”.
    if GENERIC.contains(&label) || label == "vocal chorus" || label.starts_with("vocal chorus ") {
        "vocals"
    } else {
        label
    }
}

fn supports_artist(source: &Source, artist: &Artist, external_release: bool) -> bool {
    if artist.role == ArtistRole::Vocal {
        return verified_vocals(source).any(|credit| matches_name(&credit, &artist.name));
    }
    labels(&source.text).any(|(label, value)| {
        if !names(&value).any(|credit| matches_name(credit, &artist.name)) {
            return false;
        }
        match artist.role {
            ArtistRole::Vocal => false,
            ArtistRole::Credited => {
                (external_release && matches!(label.as_str(), "artist" | "artists"))
                    || matches!(
                        label.as_str(),
                        "official artist" | "recording artist" | "release artist" | "main artist"
                    )
            }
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

fn split_feature(billing: &str) -> impl Iterator<Item = &str> {
    let lower = billing.to_ascii_lowercase();
    let (primary, feature) = ["feat. ", "feat ", "featuring ", "ft. "]
        .into_iter()
        .find_map(|marker| {
            let index = lower.find(marker)?;
            let before = billing[..index].trim_end();
            if index > 0 && !billing[..index].ends_with([' ', '(', '（', '[']) {
                return None;
            }
            let feature = billing[index + marker.len()..]
                .split([')', '）', ']'])
                .next()?;
            Some((before.trim_end_matches(['(', '（', '[']), feature))
        })
        .unwrap_or((billing, ""));
    [primary, feature].into_iter().flat_map(names)
}

fn featured_in_heading(heading: &str) -> impl Iterator<Item = &str> {
    let title = without_video_suffix(page_title(heading));
    let lower = title.to_ascii_lowercase();
    ["feat. ", "feat ", "featuring ", "ft. "]
        .into_iter()
        .filter_map(move |marker| {
            let offset = lower.find(marker)?;
            (offset == 0 || !lower.as_bytes()[offset - 1].is_ascii_alphanumeric())
                .then_some(&title[offset..])
        })
        .flat_map(split_feature)
}

pub(super) fn billed_artists(source: &Source) -> impl Iterator<Item = String> {
    let explicit_billing = labels(&source.text).filter(|(label, _)| {
        matches!(
            label.as_str(),
            "artist"
                | "artists"
                | "official artist"
                | "recording artist"
                | "release artist"
                | "main artist"
                | "featured artist"
                | "featured artists"
        )
    });
    explicit_billing
        .flat_map(|(_, value)| split_feature(&value).map(str::to_owned).collect::<Vec<_>>())
        .chain(featured_in_heading(&source.title).map(str::to_owned))
        .chain(distributor_credit(source).into_iter().flat_map(|credit| {
            credit
                .artists
                .split(" · ")
                .flat_map(split_feature)
                .map(str::to_owned)
        }))
}

pub(super) struct DistributorCredit<'a> {
    pub title: &'a str,
    artists: &'a str,
    pub release: Option<&'a str>,
    pub release_year: Option<u16>,
}

pub(super) fn distributor_credit(source: &Source) -> Option<DistributorCredit<'_>> {
    video_id(&source.url)?;
    let mut lines = source
        .text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    lines.find(|line| line.starts_with("Provided to YouTube by "))?;
    let (title, artists) = lines.next()?.split_once(" · ")?;
    let release = lines.next().filter(|line| {
        !line.contains(':') && !line.starts_with(['℗', '©']) && !line.starts_with("Auto-generated")
    });
    let release_year = source.text.lines().find_map(|line| {
        let date = line.trim().strip_prefix("Released on: ")?;
        let (year, day) = date.split_once('-')?;
        if year.len() != 4 || day.len() != 5 {
            return None;
        }
        let (month, day) = day.split_once('-')?;
        let year = year.parse::<u16>().ok()?;
        ((1877..=2100).contains(&year)
            && (1..=12).contains(&month.parse::<u8>().ok()?)
            && (1..=31).contains(&day.parse::<u8>().ok()?))
        .then_some(year)
    });
    source
        .text
        .contains("Auto-generated by YouTube.")
        .then_some(DistributorCredit {
            title,
            artists,
            release,
            release_year,
        })
}

pub(super) fn verified_vocals(source: &Source) -> impl Iterator<Item = String> {
    labels(&source.text).flat_map(|(label, value)| {
        // Some releases bill a project and put the actual roster inside the same credit.
        let roster = value.split_once(['(', '（']).and_then(|(_, nested)| {
            let (list_label, names) = nested.split_once([':', '：'])?;
            if !matches!(words(list_label).as_str(), "歌唱メンバー" | "vocal members") {
                return None;
            }
            names.split_once([')', '）']).map(|(names, _)| names)
        });
        let explicit = matches!(
            label.as_str(),
            "歌唱メンバー" | "vocal members" | "performing vocalists"
        );
        let roster = roster.filter(|_| vocal_label(&label) == "vocals");
        names(&value)
            .filter(|name| {
                roster.is_none() && (explicit || is_lead(&label, &value, &source.title, name))
            })
            .chain(roster.into_iter().flat_map(names))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    })
}

fn recording_credit(source: &Source, name: &str, target: Target<'_>) -> bool {
    if labels(&source.text).any(|(label, value)| {
        matches!(
            label.as_str(),
            "artist"
                | "artists"
                | "official artist"
                | "recording artist"
                | "release artist"
                | "main artist"
                | "featured artist"
                | "featured artists"
        ) && split_feature(&value).any(|credit| matches_name(credit, name))
    }) {
        return true;
    }
    // A feature explicitly named in the exact video's billing credits an artist, without a role.
    let featured = featured_in_heading(&source.title).any(|credit| matches_name(credit, name));
    featured
        || (target
            .artist
            .is_some_and(|artist| split_feature(artist).any(|credit| matches_name(credit, name)))
            && (headings(source).any(|heading| contains_phrase(heading, name))
                || contains_phrase(&source.text, name)))
        || credited_in_heading(source, name, target.title)
}

pub(super) fn release_type_for(source: &Source, release_title: &str, release_type: &str) -> bool {
    let mut formats = labels(&source.text)
        .filter(|(label, _)| matches!(label.as_str(), "album" | "single" | "ep" | "compilation"))
        .peekable();
    if formats.peek().is_some() {
        return formats
            .any(|(kind, title)| kind == release_type && matches_name(&title, release_title));
    }
    if dedicated_release_format(source, release_title, release_type) {
        return true;
    }
    let mut titles = labels(&source.text).filter(|(label, _)| label == "release title");
    titles
        .next()
        .is_some_and(|(_, title)| matches_name(&title, release_title))
        && titles.next().is_none()
        && explicitly_labeled(source, release_type, &["release type", "format"])
}

fn dedicated_release_format(source: &Source, title: &str, kind: &str) -> bool {
    if !release_page(source)
        || !headings(source).any(|heading| contains_phrase(page_title(heading), title))
    {
        return false;
    }
    source.text.lines().take(35).any(|line| {
        let plain = words(line);
        match kind {
            "single" => {
                plain == "single"
                    || plain == "digital single"
                    || (line.ends_with("シングル") && !line.contains(':'))
            }
            "album" | "ep" | "compilation" => plain == kind,
            _ => false,
        }
    })
}

pub(super) fn verified_lead_missing(source: &Source, artists: &[Artist]) -> bool {
    verified_vocals(source).any(|name| {
        !artists
            .iter()
            .any(|artist| artist.role == ArtistRole::Vocal && matches_name(&name, &artist.name))
    })
}

pub(super) fn contradicts_vocal(source: &Source, name: &str) -> bool {
    labels(&source.text).any(|(label, value)| {
        matches!(
            label.as_str(),
            "backing vocals" | "background vocals" | "additional vocals"
        ) && names(&value).any(|credit| matches_name(credit, name))
    })
}

pub(super) fn mentions_vocal(source: &Source, name: &str) -> bool {
    labels(&source.text).any(|(label, value)| {
        vocal_label(&label) == "vocals" && names(&value).any(|credit| matches_name(credit, name))
    })
}

pub(super) fn claim_supported(
    field: Field,
    source: &Source,
    value: &Value,
    target: Target<'_>,
) -> bool {
    let text = value.as_str().unwrap_or_default();
    match field {
        Field::Title => {
            headings(source).any(|heading| contains_phrase(heading, text))
                || explicitly_labeled(source, text, &["track title", "song title", "title"])
        }
        Field::AlternativeTitles => {
            headings(source).any(|heading| contains_phrase(heading, text))
                || explicitly_labeled(
                    source,
                    text,
                    &[
                        "alternative title",
                        "english title",
                        "romanized title",
                        "also known as",
                    ],
                )
        }
        Field::VersionLabel => {
            headings(source).any(|heading| contains_phrase(heading, text))
                || explicitly_labeled(source, text, &["version", "version label"])
        }
        Field::Artists => serde_json::from_value::<Artist>(value.clone()).is_ok_and(|artist| {
            supports_artist(source, &artist, release_page(source))
                || (artist.role == ArtistRole::Credited
                    && recording_credit(source, &artist.name, target))
        }),
        Field::ArtistGroups => {
            explicitly_labeled(
                source,
                text,
                &["group", "artist group", "unit", "performing group"],
            ) || (target
                .artist
                .is_some_and(|artist| matches_name(artist, text))
                && credited_in_heading(source, text, target.title))
        }
        Field::Album => {
            explicitly_labeled(
                source,
                text,
                &["album", "single", "ep", "compilation", "release title"],
            ) || ["album", "single", "ep", "compilation"]
                .iter()
                .any(|kind| dedicated_release_format(source, text, kind))
                || distributor_credit(source)
                    .and_then(|credit| credit.release)
                    .is_some_and(|release| matches_name(release, text))
        }
        Field::ReleaseType => {
            labels(&source.text).any(|(label, value)| {
                label == text
                    || (matches!(label.as_str(), "release type" | "format")
                        && matches_name(&value, text))
            }) || dedicated_release_format(source, page_title(&source.title), text)
        }
        Field::AlternativeAlbumTitles => explicitly_labeled(
            source,
            text,
            &[
                "alternative album title",
                "english album title",
                "romanized album title",
                "alternative release title",
            ],
        ),
        Field::ReleaseYear => source.text.lines().flat_map(credit_segments).any(|line| {
            if !super::providers::has_release(&line.to_lowercase()) {
                return false;
            }
            let mut years = line
                .split(|c: char| !c.is_ascii_digit())
                .filter(|part| part.len() == 4)
                .filter_map(|part| part.parse::<u64>().ok())
                .filter(|year| (1877..=2100).contains(year));
            years.next() == value.as_u64() && years.all(|year| Some(year) == value.as_u64())
        }),
        Field::IsCover => {
            let cover = headings(source).any(|heading| {
                let title = words(without_video_suffix(page_title(heading)));
                title.ends_with(" cover")
                    || title.starts_with("cover ")
                    || heading.contains("歌ってみた")
            }) || labels(&source.text).any(|(label, _)| {
                matches!(label.as_str(), "cover by" | "cover of" | "original artist")
            }) || source.text.lines().flat_map(credit_segments).any(|line| {
                let line = words(line);
                line.starts_with("this is a cover ") || line.starts_with("this song is a cover ")
            });
            if value == true {
                cover
            } else {
                !cover
                    && (headings(source).any(|heading| {
                        contains_phrase(heading, "original song")
                            || heading.contains("オリジナル曲")
                    }) || source
                        .text
                        .lines()
                        .any(|line| contains_phrase(line, "original song") && !line.contains(':')))
            }
        }
        Field::IsInstrumental => {
            if value == true {
                headings(source).any(|heading| contains_phrase(heading, "instrumental"))
                    || source.text.lines().any(|line| {
                        let line = words(line);
                        line.starts_with("instrumental single")
                            || line.starts_with("this is an instrumental")
                            || line.starts_with("instrumental version")
                            || line == "no vocals"
                    })
            } else {
                labels(&source.text).any(|(label, _)| {
                    matches!(
                        vocal_label(&label),
                        "vocals"
                            | "vocal"
                            | "lead vocal"
                            | "lead vocals"
                            | "main vocals"
                            | "featured vocals"
                            | "backing vocals"
                            | "歌唱"
                            | "演唱"
                            | "主唱"
                            | "ボーカル"
                            | "보컬"
                    )
                }) || headings(source).any(|heading| contains_phrase(heading, "vocal version"))
            }
        }
    }
}

pub(super) fn alias_supported(source: &Source, name: &str, alias: &str) -> bool {
    labels(&source.text).any(|(label, value)| {
        matches!(
            label.as_str(),
            "artist alias" | "aka" | "also known as" | "alternative artist name"
        ) && contains_phrase(&value, name)
            && contains_phrase(&value, alias)
    }) || labels(&source.text).any(|(_, value)| {
        names(&value).any(|entry| {
            entry
                .split_once(['(', '（'])
                .is_some_and(|(primary, alternate)| {
                    matches_name(primary, name) && matches_name(alternate, alias)
                })
        })
    })
}

pub(super) fn official_version_title(source: &Source, title: &str, label: &str) -> Option<String> {
    let full = format!("{} {}", words(title), words(label));
    headings(source)
        .map(|heading| {
            without_video_suffix(page_title(heading))
                .trim_start_matches('#')
                .trim()
        })
        .find(|heading| words(heading) == full)
        .map(str::to_owned)
}

fn credited_in_heading(source: &Source, artist: &str, title: &str) -> bool {
    let artist = words(artist);
    let title = words(title);
    if artist.is_empty() || title.is_empty() {
        return false;
    }
    let credit_first = format!("{artist} {title}");
    let title_first = format!("{title} {artist}");
    headings(source).any(|heading| {
        let heading = words(page_title(heading));
        heading == credit_first || heading == title_first
    })
}

fn headings(source: &Source) -> impl Iterator<Item = &str> {
    std::iter::once(source.title.as_str())
        .chain(source.text.lines().filter(|line| line.starts_with('#')))
}

fn explicitly_labeled(source: &Source, value: &str, allowed_labels: &[&str]) -> bool {
    labels(&source.text).any(|(label, credit)| {
        allowed_labels.contains(&label.as_str()) && contains_phrase(&credit, value)
    })
}

pub(super) fn validate(proposal: &mut Proposal, target: Target<'_>) {
    let mut uncertain: BTreeSet<_> = proposal
        .uncertain_fields
        .take()
        .unwrap_or_default()
        .into_iter()
        .collect();
    let mut exact = BTreeSet::new();
    let mut candidates = BTreeSet::new();
    let mut other = BTreeSet::new();
    for source in &proposal.sources {
        let relation = relation(source, target);
        if relation.confirms_recording() {
            exact.insert(source.id);
        } else if relation == Relation::ReleaseCandidate {
            candidates.insert(source.id);
        } else if relation == Relation::DifferentVideo {
            other.insert(source.id);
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
        // Matching release pages without a video link can contribute suggestions for review.
        ids.retain(|id| {
            exact.contains(id)
                || candidates.contains(id)
                || (key == "title"
                    && exact.is_empty()
                    && proposal.sources.iter().any(|s| s.id == *id)
                    && !other.contains(id))
        });
        if ids.len() != original_count || ids.iter().any(|id| candidates.contains(id)) {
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
            headings(s).any(|heading| contains_phrase(heading, value))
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
            headings(s).any(|heading| contains_phrase(heading, value))
                || explicitly_labeled(s, value, &["version", "version label"])
        })
    });
    if let Some(artists) = &mut fields.artists {
        artists.retain_mut(|artist| {
            if fields.is_instrumental == Some(true) && matches!(artist.role, ArtistRole::Vocal) {
                return false;
            }
            let supported = supports("artists", &|s| {
                supports_artist(s, artist, release_page(s))
                    || (release_page(s)
                        && fields.is_instrumental == Some(true)
                        && matches!(artist.role, ArtistRole::Credited)
                        && credited_in_heading(
                            s,
                            &artist.name,
                            fields.title.as_deref().unwrap_or(target.title),
                        ))
            });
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
                    names(&value).any(|name| {
                        is_lead(&label, &value, &source.title, name)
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
                ) || (release_page(s)
                    && target
                        .artist
                        .is_some_and(|artist| matches_name(artist, value))
                    && credited_in_heading(
                        s,
                        value,
                        fields.title.as_deref().unwrap_or(target.title),
                    ))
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

    #[test]
    fn reads_explicit_credits_in_markdown_and_localized_prefixes() {
        let source = Source {
            id: 1,
            url: "https://label.example/music/track".into(),
            title: "Song".into(),
            text: "| Lead vocals | [Singer](https://label.example/singer) |\n演唱 Akie 秋绘\nMusic production: Someone Else".into(),
        };
        for name in ["Singer", "Akie 秋绘"] {
            let artist = Artist {
                name: name.into(),
                aliases: Vec::new(),
                role: ArtistRole::Vocal,
            };
            assert!(supports_artist(&source, &artist, true));
        }
        let producer = Artist {
            name: "Someone Else".into(),
            aliases: Vec::new(),
            role: ArtistRole::Vocal,
        };
        assert!(!supports_artist(&source, &producer, true));
    }

    #[test]
    fn distinguishes_a_linked_release_from_unconfirmed_and_alternate_versions() {
        let target = Target {
            id: "0o3VrBLh8jI",
            title: "Kirameki Rider☆",
            artist: Some("hololive IDOL PROJECT"),
        };
        let mut page = Source {
            id: 1,
            url: "https://label.example/music/kirameki-rider".into(),
            title: "hololive IDOL PROJECT Kirameki Rider☆ | MUSIC".into(),
            text: "2020/2/24 on sale".into(),
        };
        assert!(relation(&page, target) == Relation::ReleaseCandidate);
        assert!(
            relation(
                &page,
                Target {
                    artist: None,
                    ..target
                }
            ) == Relation::Unverified
        );
        page.title = "キラメキライダー☆".into();
        page.text
            .push_str("\n[Video](https://www.youtube-nocookie.com/embed/0o3VrBLh8jI)");
        assert!(relation(&page, target) == Relation::LinkedRelease);
        assert!(
            relation(
                &page,
                Target {
                    id: "jXOQijJsgak",
                    title: "Kirameki Rider (Midnight ver.)",
                    ..target
                }
            ) == Relation::Unverified
        );
        page.title = "Kirameki Rider (Midnight ver.)".into();
        assert_eq!(release_priority(&page, target), None);
        assert!(relation(&page, target) == Relation::Unverified);
        page.title = "Kirameki Rider☆".into();
        page.text
            .push_str("\n[Alternate](https://youtu.be/jXOQijJsgak)");
        assert!(relation(&page, target) == Relation::Unverified);
        page.url = "https://label.example/".into();
        page.text = "Watch https://youtu.be/0o3VrBLh8jI".into();
        assert!(relation(&page, target) == Relation::Unverified);
    }

    #[test]
    fn separates_ancillary_links_and_reads_localized_release_details() {
        let target = Target {
            id: "abcdefghijk",
            title: "Northern Lights",
            artist: Some("Aurora Unit"),
        };
        let mut page = Source {
            id: 1,
            url: "https://label.example/music/northern-lights".into(),
            title: "Northern Lights | Music".into(),
            text: "* Aurora Unit 13thシングル\n# Northern Lights\n2022年11月23日発売\nVocal・Chorus・Mix: Singer\n[Anniversary concert](https://youtu.be/12345678901)\n[Music video](https://youtu.be/abcdefghijk)".into(),
        };
        assert_eq!(relation(&page, target), Relation::LinkedRelease);
        assert!(release_type_for(&page, "Northern Lights", "single"));
        assert!(claim_supported(
            Field::ReleaseYear,
            &page,
            &serde_json::json!(2022),
            target
        ));
        assert!(claim_supported(
            Field::IsInstrumental,
            &page,
            &serde_json::json!(false),
            target
        ));
        assert_eq!(
            relation(
                &page,
                Target {
                    id: "12345678901",
                    ..target
                }
            ),
            Relation::Unverified
        );
        page.title = "Aurora Unit New Album".into();
        page.text = "* ALBUM\n01. An opening track\n02.『Northern Lights』".into();
        assert_eq!(relation(&page, target), Relation::ReleaseCandidate);
    }
}
