use std::{io, thread};

use tokio::sync::mpsc;

/// A thread that owns a model and serves requests in order.
///
/// Dropping it waits for the model to be released. Otherwise the process could
/// end in the middle of it, which crashes the graphics driver's cleanup.
#[derive(Debug)]
pub(crate) struct Worker<Request> {
    /// Always present, except while being dropped.
    requests: Option<mpsc::Sender<Request>>,
    thread: Option<thread::JoinHandle<()>>,
}

/// The thread ended and can no longer answer.
#[derive(Debug)]
pub(crate) struct Stopped;

impl<Request: Send + 'static> Worker<Request> {
    pub fn spawn(
        name: &str,
        capacity: usize,
        serve: impl FnOnce(mpsc::Receiver<Request>) + Send + 'static,
    ) -> io::Result<Self> {
        let (requests, queue) = mpsc::channel(capacity);
        let thread = thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || serve(queue))?;
        Ok(Self {
            requests: Some(requests),
            thread: Some(thread),
        })
    }

    pub async fn send(&self, request: Request) -> Result<(), Stopped> {
        let requests = self.requests.as_ref().ok_or(Stopped)?;
        requests.send(request).await.map_err(|_| Stopped)
    }
}

impl<Request> Drop for Worker<Request> {
    fn drop(&mut self) {
        // Closing the queue is what tells the thread to finish.
        self.requests = None;
        if let Some(thread) = self.thread.take() {
            // A panic there was already reported, and there is nothing to undo.
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    use super::*;

    #[tokio::test]
    async fn dropping_waits_for_the_thread() {
        let finished = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&finished);
        let worker = Worker::spawn("test", 1, move |mut queue: mpsc::Receiver<()>| {
            while queue.blocking_recv().is_some() {}
            thread::sleep(std::time::Duration::from_millis(50));
            flag.store(true, Ordering::Release);
        })
        .unwrap();
        worker.send(()).await.unwrap();
        drop(worker);
        assert!(finished.load(Ordering::Acquire));
    }
}
