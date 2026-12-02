//! What a page may load. `data:` URLs are answered from the URL itself; a
//! remote (`http(s)`) one goes to the host's [`ImageFetcher`] when it set one,
//! on a few worker threads, and gets nothing otherwise. esMail's sanitiser has
//! already dropped style sheet links and `@import`, so a remote request is an
//! image, and nothing remote ever holds up the first paint.

mod data_url;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request};

/// Fetches a remote image: the bytes at an `http(s)` URL, or `None`. It runs
/// on the view's fetch threads and may block.
pub type ImageFetcher = Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

/// How many remote images are fetched at once.
const FETCH_THREADS: usize = 4;

/// The engine's remote images: the host's fetcher, the page they are for and
/// what that page has fetched so far, so laying it out again (a new width)
/// does not fetch them again.
pub(crate) struct Images {
    fetcher: Mutex<Option<ImageFetcher>>,
    page: AtomicU64,
    cache: Mutex<HashMap<String, Bytes>>,
    /// The fetch threads' queue, started at the first remote image.
    jobs: Mutex<Option<Sender<Job>>>,
}

struct Job {
    page: u64,
    url: String,
    handler: Box<dyn NetHandler>,
}

impl Images {
    pub(crate) fn new() -> Arc<Images> {
        Arc::new(Images {
            fetcher: Mutex::new(None),
            page: AtomicU64::new(0),
            cache: Mutex::new(HashMap::new()),
            jobs: Mutex::new(None),
        })
    }

    /// Sets the fetcher for the pages loaded from now on (`None`: no remote
    /// image is loaded).
    pub(crate) fn set_fetcher(&self, fetcher: Option<ImageFetcher>) {
        *lock(&self.fetcher) = fetcher;
    }

    /// Switches to `page`: what was fetched for the last one is forgotten, and
    /// its fetches still queued are dropped.
    pub(crate) fn start_page(&self, page: u64) {
        // Under the cache's lock, so a fetch finishing for the last page
        // cannot slip its image into this one's cache.
        let mut cache = lock(&self.cache);
        self.page.store(page, Ordering::SeqCst);
        cache.clear();
    }

    /// The net provider for a document of `page`.
    pub(crate) fn provider(self: &Arc<Self>, page: u64) -> Arc<dyn NetProvider> {
        Arc::new(PageNet {
            images: Arc::clone(self),
            page,
        })
    }

    fn fetch(self: &Arc<Self>, page: u64, url: String, handler: Box<dyn NetHandler>) {
        if lock(&self.fetcher).is_none() {
            return handler.bytes(url, Bytes::new());
        }
        // The handler decodes the image: not under the cache's lock.
        let cached = lock(&self.cache).get(&url).cloned();
        if let Some(bytes) = cached {
            return handler.bytes(url, bytes);
        }
        let mut jobs = lock(&self.jobs);
        let jobs = jobs.get_or_insert_with(|| self.start_threads());
        let _ = jobs.send(Job { page, url, handler });
    }

    /// The fetch threads hold the queue's receiving end and a weak reference
    /// back, so they end with the engine.
    fn start_threads(self: &Arc<Self>) -> Sender<Job> {
        let (tx, rx) = mpsc::channel();
        let rx = Arc::new(Mutex::new(rx));
        for n in 0..FETCH_THREADS {
            let (rx, images) = (Arc::clone(&rx), Arc::downgrade(self));
            if let Err(e) = std::thread::Builder::new()
                .name(format!("blitz-d2d-fetch-{n}"))
                .spawn(move || fetch_loop(&rx, &images))
            {
                log::error!("blitz-view-d2d: could not start a fetch thread: {e}");
            }
        }
        tx
    }
}

fn fetch_loop(jobs: &Mutex<Receiver<Job>>, images: &Weak<Images>) {
    loop {
        let Ok(job) = lock(jobs).recv() else { return };
        let Some(images) = images.upgrade() else {
            return;
        };
        // A job for an earlier page goes unanswered: its document is gone.
        if job.page != images.page.load(Ordering::SeqCst) {
            continue;
        }
        let fetcher = lock(&images.fetcher).clone();
        let bytes = fetcher
            .and_then(|fetch| fetch(&job.url))
            .map_or_else(Bytes::new, Bytes::from);
        if !bytes.is_empty() {
            let mut cache = lock(&images.cache);
            if job.page == images.page.load(Ordering::SeqCst) {
                cache.insert(job.url.clone(), bytes.clone());
            }
        }
        job.handler.bytes(job.url, bytes);
    }
}

/// One document's requests.
struct PageNet {
    images: Arc<Images>,
    page: u64,
}

impl NetProvider for PageNet {
    fn fetch(&self, _doc_id: usize, request: Request, handler: Box<dyn NetHandler>) {
        let url = request.url.as_str();
        if matches!(request.url.scheme(), "http" | "https") {
            return self.images.fetch(self.page, url.to_string(), handler);
        }
        // An empty answer rather than none: Blitz holds painting until every
        // render-blocking request has answered.
        let body = data_url::decode(url).unwrap_or_default();
        handler.bytes(url.to_string(), Bytes::from(body));
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    use super::*;

    struct Answer(Sender<(String, Bytes)>);

    impl NetHandler for Answer {
        fn bytes(self: Box<Self>, url: String, bytes: Bytes) {
            let _ = self.0.send((url, bytes));
        }
    }

    fn request(net: &dyn NetProvider, url: &str) -> Bytes {
        let (tx, rx) = mpsc::channel();
        let request = Request::get(url::Url::parse(url).unwrap());
        net.fetch(0, request, Box::new(Answer(tx)));
        rx.recv_timeout(Duration::from_secs(5)).unwrap().1
    }

    fn counting_fetcher(calls: &Arc<AtomicUsize>) -> ImageFetcher {
        let calls = Arc::clone(calls);
        Arc::new(move |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            Some(b"GIF89a".to_vec())
        })
    }

    #[test]
    fn without_a_fetcher_nothing_remote_is_requested() {
        let calls = Arc::new(AtomicUsize::new(0));
        let images = Images::new();
        images.set_fetcher(Some(counting_fetcher(&calls)));
        images.set_fetcher(None);
        images.start_page(1);
        assert!(request(&*images.provider(1), "https://t.example/pixel.gif").is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_page_fetches_each_image_once() {
        let calls = Arc::new(AtomicUsize::new(0));
        let images = Images::new();
        images.set_fetcher(Some(counting_fetcher(&calls)));
        images.start_page(1);
        let net = images.provider(1);
        assert_eq!(&request(&*net, "https://t.example/a.gif")[..], b"GIF89a");
        assert_eq!(
            &request(&*images.provider(1), "https://t.example/a.gif")[..],
            b"GIF89a"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        images.start_page(2);
        request(&*images.provider(2), "https://t.example/a.gif");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn data_urls_and_other_schemes_never_reach_the_fetcher() {
        let calls = Arc::new(AtomicUsize::new(0));
        let images = Images::new();
        images.set_fetcher(Some(counting_fetcher(&calls)));
        let net = images.provider(0);
        assert_eq!(&request(&*net, "data:,hi")[..], b"hi");
        assert!(request(&*net, "file:///c:/secret.png").is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }
}
