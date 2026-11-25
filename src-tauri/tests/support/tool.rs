//! Deterministic executable fixture, excluded from normal application builds.
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{io::Write, path::PathBuf};
const ARTIST: &str = "UC1234567890123456789012";
const CHANNEL: &str = "UC0000000000000000000000";
const BACKUP_CHANNEL: &str = "UC1111111111111111111111";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(index) = args.iter().position(|s| s == "ResonanceBridge") {
        match args[index + 1].as_str() {
            "version" => println!("NewPipe fixture 1.0"),
            "search" => {
                let query = search_query(&args[index + 2]);
                if query.contains("bothfail") {
                    eprintln!("NewPipe failed");
                    std::process::exit(1);
                }
                assert_eq!(args[index + 5], "20");
                let offset: usize = args[index + 4].parse().unwrap();
                if query == "explode pagination" {
                    print_search_page(offset, args[index + 3] == "music");
                    return;
                }
                println!(
                    "{}",
                    serde_json::json!({"entries":[{"id":"abcdefghijk","title":"NewPipe Song","uploader":"Uploader Channel","duration":1}]})
                );
            }
            "search-artists" => {
                let query = search_query(&args[index + 2]);
                let music = args[index + 3] == "music";
                if query == "bothfail" || (query == "partial" && music) {
                    eprintln!("Artist search unavailable");
                    std::process::exit(1);
                }
                let offset: usize = args[index + 4].parse().unwrap();
                if query == "artist pages" && music {
                    let entries: Vec<_> = (offset..(offset + 21).min(23))
                        .map(|n| {
                            serde_json::json!({
                                "name": format!("Artist {n}"),
                                "url": format!("https://music.youtube.com/browse/UC{n:022}"),
                            })
                        })
                        .collect();
                    println!("{}", serde_json::json!({"entries":entries}));
                    return;
                }
                assert_eq!(offset, 0, "exhausted providers should not be queried again");
                let entries = if music {
                    serde_json::json!([{"name":"Fixture Artist","url":format!("https://music.youtube.com/browse/{ARTIST}"),"thumbnail":"https://yt3.googleusercontent.com/avatar"}])
                } else {
                    serde_json::json!([
                        {"name":"Fixture Artist - Topic","url":format!("https://www.youtube.com/channel/{ARTIST}")},
                        {"name":"Fixture Channel","url":format!("https://www.youtube.com/channel/{CHANNEL}")},
                        {"name":"Wrong Host","url":format!("https://youtube.test/channel/{CHANNEL}")}
                    ])
                };
                println!("{}", serde_json::json!({"entries":entries}));
            }
            "channel-videos" => {
                let args = &args[index + 2..];
                assert_eq!(args[0], BACKUP_CHANNEL);
                assert_eq!(args[2], "30");
                let offset: usize = args[1].parse().unwrap();
                let mut entries = vec![
                    serde_json::json!({"id":format!("{:011}", offset+1), "title":"Backup catalogue video"}),
                ];
                if offset == 0 {
                    entries.extend((2..=31).map(
                        |n| serde_json::json!({"id":format!("{n:011}"),"title":"Another upload"}),
                    ));
                } else {
                    entries.push(serde_json::json!({"id":format!("{:011}", offset+2),"title":"Backup 唱 Acoustic Version"}));
                }
                println!(
                    "{}",
                    serde_json::json!({"channel_id":BACKUP_CHANNEL,"channel":"Backup Channel","entries":entries})
                );
            }
            "resolve" => {
                if args[index + 2] == "unsafe_____" {
                    println!("{{\"url\":\"http://127.0.0.1/private\"}}");
                } else {
                    println!(
                        "{}",
                        serde_json::json!({"url":format!("https://newpipe.example.googlevideo.com/audio?id={}", args[index + 2]),"http_headers":{"User-Agent":"newpipe-fixture"}})
                    );
                }
            }
            _ => std::process::exit(1),
        }
        return;
    }
    if let Some(index) = args.iter().position(|v| v == "-i") {
        let source = &args[index + 1];
        if source.contains("allfail____") {
            eprintln!("FFmpeg conversion failed");
            std::process::exit(1);
        }
        println!("out_time_us=500000");
        std::io::stdout().flush().unwrap();
        if source.contains("slowbackup_") {
            std::thread::sleep(std::time::Duration::from_secs(30));
        }
        write_wave(&PathBuf::from(args.last().unwrap()));
        return;
    }
    if args.iter().any(|v| v == "--version" || v == "-version") {
        println!("fixture 1.0");
        return;
    }
    let target = args.last().unwrap();
    if target.contains("explode")
        || target.contains("fail_______")
        || target.contains("bothfail")
        || target.contains("allfail____")
        || target.contains("slowbackup_")
    {
        eprintln!("Extractor unavailable");
        std::process::exit(1);
    }
    if args.iter().any(|v| v == "--flat-playlist") {
        if let Ok(url) = reqwest::Url::parse(target)
            && url.path().ends_with("/search")
            && url.host_str() == Some("www.youtube.com")
        {
            let query = url.query_pairs().find(|(key, _)| key == "query").unwrap().1;
            let range = &args[args
                .iter()
                .position(|arg| arg == "--playlist-items")
                .unwrap()
                + 1];
            let entries: Vec<_> = match (query.as_ref(), range.as_str()) {
                ("唱 & live?", "1:31") => (1..32)
                    .map(|n| {
                        serde_json::json!({
                            "id":format!("{n:011}"), "title":format!("唱 live {n}"),
                            "channel_id":if n == 2 { BACKUP_CHANNEL } else { CHANNEL }
                        })
                    })
                    .collect(),
                ("唱 & live?", "30031:30061") => {
                    vec![serde_json::json!({"id":"00000030031","title":"A late result"})]
                }
                ("no hits", "1:31") => vec![],
                _ => panic!("unexpected channel search request {query} {range}"),
            };
            println!(
                "{}",
                serde_json::json!({"channel_id":CHANNEL,"channel":"Fixture Channel","entries":entries})
            );
            return;
        }
        if target == &format!("https://www.youtube.com/channel/{BACKUP_CHANNEL}/videos") {
            println!(
                "{}",
                serde_json::json!({"channel_id":CHANNEL, "entries":[]})
            );
            return;
        }
        if target == &format!("https://www.youtube.com/channel/{CHANNEL}/videos") {
            let range = &args[args
                .iter()
                .position(|arg| arg == "--playlist-items")
                .unwrap()
                + 1];
            let entries: Vec<_> = match range.as_str() {
                "1:31" => 1..32,
                "31:61" => 31..33,
                _ => panic!("unexpected range {range}"),
            }
            .map(|n| serde_json::json!({"id":format!("{n:011}"),"title":format!("Video {n}"),"uploader":"Fixture Channel"}))
            .collect();
            println!(
                "{}",
                serde_json::json!({"channel_id":CHANNEL,"channel":"Fixture Channel","entries":entries})
            );
            return;
        }
        if target == "ytsearchall:pagination"
            || target.starts_with("https://music.youtube.com/search?q=pagination&sp=")
        {
            let range = &args[args
                .iter()
                .position(|arg| arg == "--playlist-items")
                .unwrap()
                + 1];
            let (first, last) = range.split_once(':').unwrap();
            let offset = first.parse::<usize>().unwrap() - 1;
            assert_eq!(last.parse::<usize>().unwrap(), offset + 21);
            print_search_page(offset, target.starts_with("https://music.youtube.com"));
            return;
        }
        println!(
            "{}",
            serde_json::json!({"entries": [
                {"id":"abcdefghijk","title":"Fixture Song","artist":"Fixture Artist","duration":1,
                "thumbnails":[{"url":"https://i.ytimg.com/vi/abcdefghijk/default.jpg"}]},
                {"id":"abcdefghijk","title":"Duplicate"}, {"id":"bad","title":"Bad"}, null
            ]})
        );
        return;
    }
    if args.iter().any(|v| v == "--dump-single-json") {
        let id = target.split("v=").nth(1).unwrap_or("abcdefghijk");
        let value = if id == "abcdefghijk" {
            serde_json::json!({"id":id,"title":"Raw Official Video", "track":"Fixture Music Title",
                "artist":"Metadata Artist", "uploader":"Unrelated Uploader", "duration":120})
        } else {
            serde_json::json!({"id":id,"title":"Video Without Music Metadata", "uploader":"Unrelated Uploader"})
        };
        println!("{value}");
        return;
    }
    if args.iter().any(|v| v == "--skip-download") {
        let url = if target.contains("unsafe_____") {
            "http://127.0.0.1/private"
        } else {
            "https://rr1.example.googlevideo.com/videoplayback?token=secret"
        };
        println!(
            "{}",
            serde_json::json!({"url":url,"http_headers":{"User-Agent":"fixture-agent"}})
        );
        return;
    }
    println!("RESONANCE_PROGRESS:25.0%");
    std::io::stdout().flush().unwrap();
    eprintln!("RESONANCE_PROGRESS:50.0%");
    if target.contains("slow_______") {
        std::thread::sleep(std::time::Duration::from_secs(30));
    }
    let folder = PathBuf::from(&args[args.iter().position(|v| v == "--paths").unwrap() + 1]);
    let path = folder.join("abcdefghijk.wav");
    write_wave(&path);
    println!(
        "RESONANCE_FILE:{}",
        serde_json::to_string(&path.to_string_lossy()).unwrap()
    );
}

fn print_search_page(offset: usize, music: bool) {
    let numbers = match (offset, music) {
        (0, true) => 1..8,
        (0, false) => 5..26,
        (20, true) => 1..1,
        (20, false) => 25..28,
        _ => panic!("unexpected search page {offset}"),
    };
    let entries: Vec<_> = numbers
        .map(|n| {
            serde_json::json!({
                "id": format!("{n:011}"),
                "title": format!("{} {n}", if music { "Music" } else { "Video" }),
            })
        })
        .collect();
    println!("{}", serde_json::json!({"entries": entries}));
}

fn search_query(encoded: &str) -> String {
    String::from_utf8(STANDARD.decode(encoded).unwrap()).unwrap()
}

fn write_wave(path: &std::path::Path) {
    // One second of PCM silence, including a complete RIFF header.
    let mut bytes = Vec::new();
    bytes.extend(b"RIFF");
    bytes.extend(16036_u32.to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16_u32.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(8000_u32.to_le_bytes());
    bytes.extend(16000_u32.to_le_bytes());
    bytes.extend(2_u16.to_le_bytes());
    bytes.extend(16_u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(16000_u32.to_le_bytes());
    bytes.resize(16044, 0);
    std::fs::write(path, bytes).unwrap();
}
