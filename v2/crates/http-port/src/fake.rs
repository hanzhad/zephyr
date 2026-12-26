//! In-memory fake HTTP transport for tests (feature = "fake").

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use crate::{HttpError, HttpMethod, HttpRequest, HttpResponse, HttpTransport};

#[derive(Default)]
struct FakeState {
    queue: VecDeque<Result<HttpResponse, HttpError>>,
    matchers: Vec<(HttpMethod, String, Result<HttpResponse, HttpError>)>,
    recorded: Vec<HttpRequest>,
}

#[derive(Clone, Default)]
pub struct FakeHttpTransport {
    state: Arc<Mutex<FakeState>>,
}

impl FakeHttpTransport {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_response(&self, result: Result<HttpResponse, HttpError>) {
        self.state
            .lock()
            .expect("fake transport mutex")
            .queue
            .push_back(result);
    }

    pub fn stub_matching(
        &self,
        method: HttpMethod,
        url_contains: impl Into<String>,
        result: Result<HttpResponse, HttpError>,
    ) {
        self.state
            .lock()
            .expect("fake transport mutex")
            .matchers
            .push((method, url_contains.into(), result));
    }

    pub fn recorded(&self) -> Vec<HttpRequest> {
        self.state
            .lock()
            .expect("fake transport mutex")
            .recorded
            .clone()
    }

    pub fn request_count(&self) -> usize {
        self.state
            .lock()
            .expect("fake transport mutex")
            .recorded
            .len()
    }
}

impl HttpTransport for FakeHttpTransport {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        let mut state = self.state.lock().expect("fake transport mutex");
        let method = request.method;
        let url = request.url.clone();
        state.recorded.push(request);

        if let Some(next) = state.queue.pop_front() {
            return next;
        }

        if let Some((_, _, response)) = state
            .matchers
            .iter()
            .find(|(m, needle, _)| *m == method && url.contains(needle.as_str()))
        {
            return response.clone();
        }

        Err(HttpError::Transport {
            message: format!("no scripted response for {method:?} {url}"),
        })
    }
}
