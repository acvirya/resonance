//! Deterministic executable fixture, excluded from normal application builds.
use std::{io::Write, path::PathBuf};
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(index) = args.iter().position(|s| s == "ResonanceBridge") {
        match args[index + 1].as_str() {
            "version" => println!("NewPipe fixture 1.0"),
            "search" => {
                if args[index + 2].contains("bothfail") {
                    eprintln!("NewPipe failed");
                    std::process::exit(1);
                }
                println!(
                    "{}",
                    serde_json::json!({"entries":[{"id":"abcdefghijk","title":"NewPipe Song","uploader":"Uploader Channel","duration":1}]})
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
