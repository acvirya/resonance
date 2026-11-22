//! Own process for fault injection; never starts or terminates the user's application.
use tauri_app_lib::catalogue::Catalogue;
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let db = Catalogue::new(std::path::Path::new(&args[2])).unwrap();
    let result = match args[1].as_str() {
        "open" => db.query(Default::default()).map(|_| ()),
        "publish" => db
            .storage()
            .publish(
                "abcdefghijk",
                &db.root().join("staging/source"),
                "m4a",
                "audio/mp4",
                true,
                db.storage().generation("abcdefghijk").unwrap().unwrap(),
                Some(b"artwork"),
            )
            .map(|_| ()),
        "import" => db
            .import_catalogue(std::path::Path::new(&args[3]))
            .map(|_| ()),
        "undo" => db.undo_change(&db.undo_history().unwrap()[0].id),
        _ => panic!("invalid fixture operation"),
    };
    if let Err(error) = result {
        eprintln!("{error}");
        std::process::exit(2);
    }
}
