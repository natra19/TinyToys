//! The real worker against a file this test holds open itself.

use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use super::*;

/// Asks the worker and waits for the answer to `check`.
fn ask(tools: &FileTools, replies: &mpsc::Receiver<Reply>, check: u64, path: PathBuf) -> Reply {
    tools.check(check, path);
    let reply = replies
        .recv_timeout(Duration::from_secs(30))
        .expect("an answer");
    assert!(matches!(&reply, Reply::FileUsers(answered, _) if *answered == check));
    reply
}

#[test]
fn a_held_file_lists_this_process_and_a_folder_is_refused() {
    let (send, replies) = mpsc::channel();
    let send = Mutex::new(send);
    let tools = FileTools::new(Arc::new(move |reply| {
        let _ = send.lock().expect("sender").send(reply);
    }));
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("held.txt");
    let file = std::fs::File::create(&path).expect("file");

    let Reply::FileUsers(_, Ok(held)) = ask(&tools, &replies, 1, path.clone()) else {
        panic!("not checked");
    };
    let own = std::process::id();
    assert!(held.iter().any(|h| h.user.identity.pid == own));

    drop(file);
    let Reply::FileUsers(_, Ok(released)) = ask(&tools, &replies, 2, path) else {
        panic!("not checked");
    };
    assert!(released.iter().all(|h| h.user.identity.pid != own));

    let refused = ask(&tools, &replies, 3, folder.path().to_owned());
    assert!(matches!(
        refused,
        Reply::FileUsers(_, Err(FileUsersError::Folder))
    ));
    tools.stop();
}
