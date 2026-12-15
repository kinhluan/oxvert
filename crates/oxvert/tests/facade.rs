//! User path through the `oxvert` facade, not through `oxvert-core`.

use std::future::poll_fn;
use std::sync::mpsc;
use std::task::Poll;
use std::time::Duration;

use oxvert::{Builder, CloseOutcome, RuntimeError, ShutdownOutcome, current_context_id};

#[test]
fn facade_runs_callback_and_async_task_then_shuts_down() {
    let runtime = Builder::new().build().expect("runtime");
    let context = runtime.create_context();
    let context_id = context.id();
    let (sender, receiver) = mpsc::channel();

    let callback_sender = sender.clone();
    context
        .execute(move || {
            callback_sender
                .send(("callback", current_context_id()))
                .expect("callback result");
        })
        .expect("submit callback");

    context
        .spawn(async move {
            yield_once().await;
            sender
                .send(("task", current_context_id()))
                .expect("task result");
        })
        .expect("submit task");

    let mut results = [
        receiver
            .recv_timeout(Duration::from_secs(2))
            .expect("first"),
        receiver
            .recv_timeout(Duration::from_secs(2))
            .expect("second"),
    ];
    results.sort_by_key(|result| result.0);
    assert_eq!(
        results,
        [("callback", Some(context_id)), ("task", Some(context_id))]
    );
    assert!(runtime.panic_reports().is_empty());

    assert_eq!(
        runtime.shutdown(Duration::from_secs(2)).expect("shutdown"),
        ShutdownOutcome::Stopped
    );
    assert_eq!(runtime.reactors_alive(), 0);
    assert_eq!(context.execute(|| {}), Err(RuntimeError::Rejected));
}

#[test]
fn facade_exposes_resource_scope_cleanup() {
    let runtime = Builder::new().build().expect("runtime");
    let scope = runtime.create_scope().expect("scope");
    let (sender, receiver) = mpsc::channel();
    for label in ["first", "second"] {
        let sender = sender.clone();
        scope
            .on_close(move || async move {
                sender.send(label).expect("hook result");
                Ok::<(), &'static str>(())
            })
            .expect("register hook");
    }

    assert_eq!(
        scope
            .close_blocking(Duration::from_secs(2))
            .expect("close scope"),
        CloseOutcome::Closed
    );
    assert_eq!(receiver.recv().unwrap(), "second");
    assert_eq!(receiver.recv().unwrap(), "first");
    assert_eq!(
        runtime.shutdown(Duration::from_secs(2)).unwrap(),
        ShutdownOutcome::Stopped
    );
}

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
