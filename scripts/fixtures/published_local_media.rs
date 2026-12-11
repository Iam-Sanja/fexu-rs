//! Copied into the disposable 0.2.0 generated app as a Cargo example.

use fexu::storage::{LocalStorage, Storage, StorageError};
use fexu::uuid::Uuid;
use std::path::Path;

const NAME: &str = "attachment.txt";
const PAYLOAD: &[u8] = b"Published Fexu 0.2.0 catalog attachment\n";
const SHA256: &str = "66edf486c3b1461b9ebd80d0642c80fd600398c935786fb992ae0722b16e70a8";

#[tokio::main]
async fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let (mode, root, owner, id) = match args.as_slice() {
        [mode, root, owner] if mode == "write" => (mode, root, owner, None),
        [mode, root, owner, id] if mode == "verify" => (mode, root, owner, Some(id)),
        _ => panic!("expected write <scratch-root> <owner> or verify <scratch-root> <owner> <id>"),
    };
    let owner = Uuid::parse_str(owner).expect("fixture owner UUID");
    let root = Path::new(root);
    if mode == "write" {
        // The script passes a new directory inside its disposable work area.
        assert!(
            !root.exists(),
            "media fixture must start with an empty root"
        );
    } else {
        assert!(root.is_dir(), "published media root must still exist");
    }
    let store = LocalStorage::open(root, 1024, &["text/plain"]).expect("open fixture storage");
    match id {
        None => {
            let file = store
                .save(owner, NAME, PAYLOAD)
                .await
                .expect("save in 0.2.0");
            assert_eq!(file.sha256, SHA256);
            println!("{}", file.id);
        }
        Some(id) => {
            let id = Uuid::parse_str(id).expect("attachment UUID recovered from catalog");
            let (file, bytes) = store
                .read_for(owner, owner, id)
                .await
                .expect("read the published attachment with the candidate");
            assert_eq!(bytes, PAYLOAD);
            assert_eq!((file.owner, file.id), (owner, id));
            assert_eq!(file.original_name, NAME);
            assert_eq!(file.content_type, "text/plain");
            assert_eq!(file.size, PAYLOAD.len() as u64);
            assert_eq!(file.sha256, SHA256);
            assert_eq!(file.expires_at, None);
            assert!(matches!(
                store.read_for(Uuid::nil(), owner, id).await,
                Err(StorageError::Forbidden)
            ));
            assert!(matches!(
                store.read(Uuid::nil(), id).await,
                Err(StorageError::NotFound)
            ));
            println!("PASS: published 0.2.0 local attachment, metadata and owner boundary survive");
        }
    }
}
