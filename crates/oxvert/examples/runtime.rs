//! Create a runtime, run a callback and an async task, then shut down.
//!
//! ```text
//! cargo run -p oxvert --example runtime
//! ```

use std::future::poll_fn;
use std::sync::mpsc;
use std::task::Poll;
use std::time::Duration;

use oxvert::{Builder, ShutdownOutcome, current_context_id};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = Builder::new().build()?;
    let context = runtime.create_context();
    let context_id = context.id();
    let (sender, receiver) = mpsc::channel();

    let callback_sender = sender.clone();
    context.execute(move || {
        let id = current_context_id().expect("callback context");
        callback_sender
            .send(("callback", id))
            .expect("callback result");
    })?;

    context.spawn(async move {
        yield_once().await;
        let id = current_context_id().expect("task context");
        sender.send(("task", id)).expect("task result");
    })?;

    let mut results = [
        receiver.recv_timeout(Duration::from_secs(2))?,
        receiver.recv_timeout(Duration::from_secs(2))?,
    ];
    results.sort_by_key(|result| result.0);
    if results != [("callback", context_id), ("task", context_id)] {
        return Err(format!("unexpected results: {results:?}").into());
    }
    println!("context {context_id}: {results:?}");

    let outcome = runtime.shutdown(Duration::from_secs(2))?;
    if outcome != ShutdownOutcome::Stopped {
        return Err(format!("shutdown returned {outcome:?}").into());
    }
    println!(
        "shutdown: {outcome:?}, reactors alive: {}",
        runtime.reactors_alive()
    );
    Ok(())
}

/// Returns `Pending` once, then `Ready`, so the task actually reaches `.await`.
async fn yield_once() {
    let mut pending = true;
    poll_fn(|context| {
        if pending {
            pending = false;
            context.waker().wake_by_ref();
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    })
    .await;
}
