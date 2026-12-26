use std::error::Error;
use std::fmt;
use std::mem;
use std::panic::{self, AssertUnwindSafe};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::Duration;

use serde::Deserialize;
use ureq::typestate::WithoutBody;
use ureq::{Agent, RequestBuilder};

use crate::schema::{RawSchema, Schema, SchemaError};

const STEAM_URL: &str = "https://api.steampowered.com/IEconItems_440";
const GAME_FILES_URL: &str =
    "https://raw.githubusercontent.com/SteamDatabase/GameTracking-TF2/master/tf";

const MAX_TRIES: u32 = 5;
const RETRY_WAIT: Duration = Duration::from_secs(1);
const MIN_UPDATE_INTERVAL: Duration = Duration::from_secs(60);

const TIMEOUT: Duration = Duration::from_secs(10);
const FILE_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const MAX_FILE_SIZE: u64 = 100 * 1024 * 1024;

/// Gets the TF2 schema and keeps it updated.
pub struct Tf2 {
    shared: Arc<Shared>,
    updater: Option<Sender<()>>,
}

struct Shared {
    downloader: Downloader,
    schema: RwLock<Arc<Schema>>,
}

impl Tf2 {
    /// Gets the schema from the TF2 API.
    pub fn new(api_key: &str) -> Result<Self, UpdateError> {
        Self::start(Downloader::new(api_key), None)
    }

    /// Gets the schema and updates it in the background (at most once a minute).
    pub fn with_auto_update(api_key: &str, interval: Duration) -> Result<Self, UpdateError> {
        let interval = interval.max(MIN_UPDATE_INTERVAL);
        Self::start(Downloader::new(api_key), Some(interval))
    }

    fn start(downloader: Downloader, interval: Option<Duration>) -> Result<Self, UpdateError> {
        let schema = RwLock::new(Arc::new(downloader.schema()?));
        let shared = Arc::new(Shared { downloader, schema });

        let updater = interval.map(|interval| {
            let (sender, stop) = mpsc::channel();
            let shared = Arc::clone(&shared);
            thread::spawn(move || run_updater(&stop, interval, || shared.update()));
            sender
        });
        Ok(Self { shared, updater })
    }

    /// Gets the latest schema.
    pub fn schema(&self) -> Arc<Schema> {
        Arc::clone(&self.shared.schema.read().unwrap())
    }

    /// Updates the schema.
    pub fn update(&self) -> Result<(), UpdateError> {
        self.shared.update()
    }
}

// Hide the API key
impl fmt::Debug for Tf2 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tf2")
            .field("auto_update", &self.updater.is_some())
            .finish_non_exhaustive()
    }
}

impl Shared {
    fn update(&self) -> Result<(), UpdateError> {
        let schema = Arc::new(self.downloader.schema()?);
        let _old = mem::replace(&mut *self.schema.write().unwrap(), schema);
        Ok(())
    }
}

fn run_updater(
    stop: &Receiver<()>,
    interval: Duration,
    update: impl Fn() -> Result<(), UpdateError>,
) {
    while stop.recv_timeout(interval) == Err(RecvTimeoutError::Timeout) {
        match panic::catch_unwind(AssertUnwindSafe(&update)) {
            Ok(Ok(())) => {}
            Ok(Err(error)) => log::error!("Schema update failed, keeping the old schema: {error}"),
            Err(_) => log::error!("Schema update panicked, keeping the old schema."),
        }
    }
}

impl RawSchema {
    /// Gets the schema files.
    pub fn download(api_key: &str) -> Result<RawSchema, DownloadError> {
        Downloader::new(api_key).files()
    }
}

struct Downloader {
    agent: Agent,
    api_key: String,
    steam_url: String,
    game_files_url: String,
    retry_wait: Duration,
}

impl Downloader {
    fn new(api_key: &str) -> Self {
        let config = Agent::config_builder()
            .timeout_connect(Some(TIMEOUT))
            .timeout_per_read(Some(TIMEOUT))
            .timeout_global(Some(FILE_TIMEOUT))
            .build();
        Self {
            agent: config.into(),
            api_key: api_key.to_string(),
            steam_url: STEAM_URL.to_string(),
            game_files_url: GAME_FILES_URL.to_string(),
            retry_wait: RETRY_WAIT,
        }
    }

    fn schema(&self) -> Result<Schema, UpdateError> {
        Ok(Schema::new(&self.files()?)?)
    }

    fn files(&self) -> Result<RawSchema, DownloadError> {
        Ok(RawSchema {
            overview: self.web_request("GetSchemaOverview", None)?.0,
            item_pages: self.item_pages()?,
            paintkits: self.game_file("resource/tf_proto_obj_defs_english.txt")?,
            items_game: self.game_file("scripts/items/items_game.txt")?,
        })
    }

    fn item_pages(&self) -> Result<Vec<String>, DownloadError> {
        let (page, mut next) = self.web_request("GetSchemaItems", None)?;
        let mut pages = vec![page];
        while let Some(start) = next {
            let (page, following) = self.web_request("GetSchemaItems", Some(start))?;
            if following.is_some_and(|following| following <= start) {
                return Err(DownloadError::Response {
                    file: "GetSchemaItems",
                    reason: "the pages never end".to_string(),
                });
            }
            pages.push(page);
            next = following;
        }
        Ok(pages)
    }

    fn web_request(
        &self,
        method: &'static str,
        start: Option<u64>,
    ) -> Result<(String, Option<u64>), DownloadError> {
        let mut tries = 1;
        loop {
            match self.try_web_request(method, start) {
                Err(_) if tries < MAX_TRIES => {
                    thread::sleep(self.retry_wait);
                    tries += 1;
                }
                result => return result,
            }
        }
    }

    fn try_web_request(
        &self,
        method: &'static str,
        start: Option<u64>,
    ) -> Result<(String, Option<u64>), DownloadError> {
        let request = self
            .agent
            .get(format!("{}/{method}/v0001", self.steam_url))
            .query("key", &self.api_key)
            .query("language", "en")
            .query_pairs(start.map(|start| ("start", start.to_string())))
            // Don't send the API key to another website
            .config()
            .max_redirects(0)
            .build();

        // Hide the API key
        let text = read_text(method, request)?.replace(&self.api_key, "");
        match serde_json::from_str::<SteamResponse>(&text) {
            Ok(response) => Ok((text, response.result.next)),
            Err(error) => Err(DownloadError::Response {
                file: method,
                reason: error.to_string(),
            }),
        }
    }

    fn game_file(&self, path: &'static str) -> Result<String, DownloadError> {
        let url = format!("{}/{path}", self.game_files_url);
        read_text(path, self.agent.get(url))
    }
}

#[derive(Deserialize)]
struct SteamResponse {
    result: SteamResult,
}

#[derive(Deserialize)]
struct SteamResult {
    next: Option<u64>,
}

fn read_text(
    file: &'static str,
    request: RequestBuilder<WithoutBody>,
) -> Result<String, DownloadError> {
    let bytes = request
        .call()
        .and_then(|mut response| {
            if response.status() != 200 {
                return Err(ureq::Error::StatusCode(response.status().as_u16()));
            }
            let body = response.body_mut().with_config();
            body.limit(MAX_FILE_SIZE).read_to_vec()
        })
        .map_err(|error| DownloadError::Request {
            file,
            reason: error.to_string(),
        })?;

    Ok(String::from_utf8(bytes)
        .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned()))
}

/// Error when a file can't be downloaded.
#[derive(Debug)]
#[non_exhaustive]
pub enum DownloadError {
    Request { file: &'static str, reason: String },
    Response { file: &'static str, reason: String },
}

impl fmt::Display for DownloadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Request { file, reason } => {
                write!(f, "{file} could not be downloaded: {reason}")
            }
            Self::Response { file, reason } => {
                write!(f, "Steam sent an invalid response for {file}: {reason}")
            }
        }
    }
}

impl Error for DownloadError {}

/// Error when the schema can't be updated.
#[derive(Debug)]
#[non_exhaustive]
pub enum UpdateError {
    Download(DownloadError),
    Schema(SchemaError),
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Download(error) => write!(f, "{error}"),
            Self::Schema(error) => write!(f, "the schema could not be built: {error}"),
        }
    }
}

impl Error for UpdateError {}

impl From<DownloadError> for UpdateError {
    fn from(error: DownloadError) -> Self {
        Self::Download(error)
    }
}

impl From<SchemaError> for UpdateError {
    fn from(error: SchemaError) -> Self {
        Self::Schema(error)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::io::{BufRead, BufReader, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU16, Ordering};
    use std::time::Instant;

    use super::*;

    const KEY: &str = "SECRET/+&%";
    const KEY_IN_URL: &str = "key=SECRET%2F%2B%26%25&";
    const HOUR: Duration = Duration::from_secs(60 * 60);

    const OVERVIEW: &str = r#"{"result": {"qualities": {}, "qualityNames": {}, "attributes": [],
        "attribute_controlled_attached_particles": []}}"#;
    const PAINTKITS: &str = "\"lang\"\n{\n\"Tokens\"\n{\n}\n}\n";
    const ITEMS_GAME: &str = "\"items_game\"\n{\n\"items\"\n{\n}\n}\n";

    type Answer = (u16, Vec<u8>);

    struct Server {
        url: String,
        paths: Arc<Mutex<Vec<String>>>,
    }

    impl Server {
        fn new(answer: impl Fn(&str, usize) -> Answer + Send + 'static) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let paths = Arc::new(Mutex::new(Vec::new()));

            let seen = Arc::clone(&paths);
            thread::spawn(move || {
                for stream in listener.incoming() {
                    let mut stream = stream.unwrap();
                    let path = read_path(&stream);
                    let before = seen.lock().unwrap().iter().filter(|p| **p == path).count();
                    seen.lock().unwrap().push(path.clone());

                    let (status, body) = answer(&path, before);
                    let head = format!(
                        "HTTP/1.1 {status} X\r\nLocation: /elsewhere\r\nContent-Length: {}\r\n\
                         Connection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(&[head.into_bytes(), body].concat());
                }
            });
            Self { url, paths }
        }

        fn downloader(&self) -> Downloader {
            Downloader {
                steam_url: self.url.clone(),
                game_files_url: self.url.clone(),
                retry_wait: Duration::from_millis(1),
                ..Downloader::new(KEY)
            }
        }

        fn requests(&self) -> usize {
            self.paths.lock().unwrap().len()
        }
    }

    fn read_path(stream: &TcpStream) -> String {
        let lines = BufReader::new(stream).lines().map(Result::unwrap);
        let request: Vec<String> = lines.take_while(|line| !line.is_empty()).collect();
        let path = request[0].split(' ').nth(1).unwrap();
        assert_eq!(path.contains(KEY_IN_URL), path.starts_with("/GetSchema"));

        let path = path.replace(KEY_IN_URL, "");
        assert!(!path.contains("SECRET") && !request[1..].concat().contains("SECRET"));
        path
    }

    fn ok(body: &str) -> Answer {
        (200, body.as_bytes().to_vec())
    }

    fn items(defindex: u32, next: Option<u64>) -> Answer {
        let next = next.map_or(String::new(), |next| format!(r#", "next": {next}"#));
        ok(&format!(
            r#"{{"result": {{"items": [{{"defindex": {defindex}, "name": "Item",
                "item_name": "Item", "item_class": "tool", "item_quality": 6,
                "proper_name": false}}]{next}}}}}"#
        ))
    }

    fn normal_answer(path: &str) -> Answer {
        match path {
            "/GetSchemaOverview/v0001?language=en" => ok(OVERVIEW),
            "/GetSchemaItems/v0001?language=en" => items(1, Some(100)),
            "/GetSchemaItems/v0001?language=en&start=100" => items(100, Some(250)),
            "/GetSchemaItems/v0001?language=en&start=250" => items(250, None),
            "/scripts/items/items_game.txt" => ok(ITEMS_GAME),
            "/resource/tf_proto_obj_defs_english.txt" => ok(PAINTKITS),
            _ => (404, Vec::new()),
        }
    }

    fn wait_until(what: &str, done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(10), "waiting: {what}");
            thread::sleep(Duration::from_millis(2));
        }
    }

    struct TestLogger;

    static LOG: Mutex<String> = Mutex::new(String::new());

    impl log::Log for TestLogger {
        fn enabled(&self, _: &log::Metadata) -> bool {
            true
        }
        fn log(&self, record: &log::Record) {
            let line = format!("{} {}\n", record.level(), record.args());
            LOG.lock().unwrap().push_str(&line);
        }
        fn flush(&self) {}
    }

    fn start_logging() {
        let _ = log::set_logger(&TestLogger);
        log::set_max_level(log::LevelFilter::Trace);
    }

    fn logged() -> String {
        LOG.lock().unwrap().clone()
    }

    #[test]
    fn downloads_every_file_and_page_once() {
        let server = Server::new(|path, _| normal_answer(path));
        let raw = server.downloader().files().unwrap();
        assert_eq!(raw.overview, OVERVIEW);
        assert_eq!(raw.items_game, ITEMS_GAME);
        assert_eq!(raw.paintkits, PAINTKITS);
        assert_eq!(server.requests(), 6);

        let schema = Schema::new(&raw).unwrap();
        let defindexes: Vec<u32> = schema.items().map(|item| item.defindex).collect();
        assert_eq!(defindexes, [1, 100, 250]);
    }

    #[test]
    fn stops_when_the_pages_go_in_circles() {
        for next in [0, 100] {
            let server = Server::new(move |path, _| match path {
                "/GetSchemaItems/v0001?language=en" => items(1, Some(100)),
                _ => items(100, Some(next)),
            });
            server.downloader().item_pages().unwrap_err();
            assert_eq!(server.requests(), 2);
        }
    }

    #[test]
    fn tries_steam_five_times() {
        let server = Server::new(|path, before| match before {
            0 => (500, Vec::new()),
            1 => (403, Vec::new()),
            2 => (302, Vec::new()),
            3 => ok("{}"),
            _ => normal_answer(path),
        });
        server.downloader().item_pages().unwrap();
        assert_eq!(server.requests(), 3 * 5);

        let server = Server::new(|_, _| (403, Vec::new()));
        let mut downloader = server.downloader();
        downloader.retry_wait = Duration::from_millis(20);
        let start = Instant::now();
        let error = downloader.files().unwrap_err().to_string();
        assert!(start.elapsed() >= Duration::from_millis(80));
        assert_eq!(server.requests(), 5);
        assert_eq!(
            error,
            "GetSchemaOverview could not be downloaded: http status: 403"
        );
    }

    #[test]
    fn tries_game_files_once() {
        let server = Server::new(|_, _| (500, Vec::new()));
        server.downloader().game_file("game.txt").unwrap_err();
        assert_eq!(server.requests(), 1);
    }

    #[test]
    fn reads_large_files_and_invalid_utf8() {
        let size = 11 * 1024 * 1024;
        let server = Server::new(move |_, _| (200, vec![0xe9; size]));
        let text = server.downloader().game_file("game.txt").unwrap();
        assert_eq!(text.chars().filter(|&c| c == '\u{fffd}').count(), size);
    }

    #[test]
    fn never_shows_the_key() {
        start_logging();
        for (status, body) in [
            (403, ""),
            (302, ""),
            (200, "[]"),
            (200, r#"{"result": {"next": "key=SECRET/+&%"}}"#),
            (200, r#"{"result": {"qualities": "key=SECRET/+&%"}}"#),
        ] {
            let server = Server::new(move |_, _| (status, body.as_bytes().to_vec()));
            let error = Tf2::start(server.downloader(), None).unwrap_err();
            assert!(!format!("{error} {error:?}").contains("SECRET"), "{error}");
            let paths = server.paths.lock().unwrap();
            assert!(!paths.contains(&"/elsewhere".to_string()));
        }

        let server = Server::new(|path, _| normal_answer(path));
        let tf2 = Tf2::start(server.downloader(), Some(HOUR)).unwrap();
        assert_eq!(format!("{tf2:?}"), "Tf2 { auto_update: true, .. }");

        let log = logged();
        assert!(log.contains("DEBUG GET http://127.0.0.1"));
        assert!(!log.contains("TRACE") && !log.contains("SECRET"));
    }

    #[test]
    fn a_failed_update_keeps_the_schema() {
        let status = Arc::new(AtomicU16::new(200));
        let answer_status = Arc::clone(&status);
        let server = Server::new(move |path, _| match answer_status.load(Ordering::SeqCst) {
            200 => normal_answer(path),
            status => (status, Vec::new()),
        });
        let tf2 = Tf2::start(server.downloader(), None).unwrap();
        let first = tf2.schema();

        status.store(500, Ordering::SeqCst);
        tf2.update().unwrap_err();
        assert!(Arc::ptr_eq(&first, &tf2.schema()));

        status.store(200, Ordering::SeqCst);
        tf2.update().unwrap();
        assert!(!Arc::ptr_eq(&first, &tf2.schema()));
    }

    #[test]
    fn updater_goes_on_after_a_failure() {
        start_logging();
        let server = Server::new(|path, before| match path {
            "/GetSchemaOverview/v0001?language=en" if (1..=5).contains(&before) => {
                (500, Vec::new())
            }
            "/GetSchemaItems/v0001?language=en" if before > 0 => items(7, None),
            _ => normal_answer(path),
        });
        let tf2 = Tf2::start(server.downloader(), Some(Duration::from_millis(5))).unwrap();
        assert!(tf2.schema().item_by_defindex(1).is_some());

        wait_until("new schema", || tf2.schema().item_by_defindex(7).is_some());
        assert!(logged().contains(
            "ERROR Schema update failed, keeping the old schema: \
             GetSchemaOverview could not be downloaded: http status: 500"
        ));
    }

    #[test]
    fn updater_goes_on_after_a_panic() {
        let (sender, stop) = mpsc::channel();
        let sender = RefCell::new(Some(sender));
        let updates = Cell::new(0);
        run_updater(&stop, Duration::from_millis(1), || {
            updates.set(updates.get() + 1);
            if updates.get() == 2 {
                sender.take();
            }
            panic!("this panic is part of the test");
        });
        assert_eq!(updates.get(), 2);
    }

    #[test]
    fn dropping_stops_the_updater() {
        let server = Server::new(|path, _| normal_answer(path));
        let tf2 = Tf2::start(server.downloader(), Some(HOUR)).unwrap();
        let shared = Arc::downgrade(&tf2.shared);
        drop(tf2);
        wait_until("updater stops", || shared.strong_count() == 0);
    }
}
