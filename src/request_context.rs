//! Bind one request's context to a shared HTTP client.
use brz_ctx::{Context, ContextBinding};
use brz_replay::context::Operation;
use reqwest::header::HeaderValue;
use reqwest::{IntoUrl, Method};

use crate::{Client, RequestBuilder, Result};

const REQUEST_META_HEADER: &str = "x-traffic-e2e-request-meta";

/// A request-scoped view of an existing connection pool.
pub struct RequestHttp<'a> {
    client: &'a Client,
    context: &'a Context,
}

impl Client {
    pub fn with_context<'a>(&'a self, context: &'a Context) -> RequestHttp<'a> {
        RequestHttp {
            client: self,
            context,
        }
    }
}

impl<'a> ContextBinding<'a, Client> for RequestHttp<'a> {
    fn bind(client: &'a Client, context: &'a Context) -> Self {
        client.with_context(context)
    }
}

impl RequestHttp<'_> {
    /// Create a request through the shared pool with the bound context.
    ///
    /// # Errors
    /// Returns an error when the URL is invalid.
    pub fn request<U: IntoUrl>(&self, method: Method, url: U) -> Result<RequestBuilder> {
        self.client
            .request(method, url)
            .map(|builder| builder.with_context(self.context))
    }

    /// Create a request with a stable metric name through the bound pool.
    ///
    /// # Errors
    /// Returns an error when the URL is invalid.
    pub fn request_named<U: IntoUrl>(
        &self,
        method: Method,
        url: U,
        metric_name: impl Into<Box<str>>,
    ) -> Result<RequestBuilder> {
        Ok(self
            .client
            .endpoint_named(url, metric_name)?
            .request(method)
            .with_context(self.context))
    }

    /// # Errors
    /// Returns an error when the URL is invalid.
    pub fn get<U: IntoUrl>(&self, url: U) -> Result<RequestBuilder> {
        self.request(Method::GET, url)
    }

    /// # Errors
    /// Returns an error when the URL is invalid.
    pub fn post<U: IntoUrl>(&self, url: U) -> Result<RequestBuilder> {
        self.request(Method::POST, url)
    }
}

pub(crate) fn attach_metadata(request: &mut reqwest::Request, context: Option<&Context>) {
    if option_env!("BRZ_REPLAY_TIMER_SOCKET").is_none() {
        return;
    }
    request.headers_mut().remove(REQUEST_META_HEADER);
    let operation = context.map_or_else(Operation::current, Operation::new);
    if let Some(operation) = operation {
        let metadata = HeaderValue::from_str(&operation.http_metadata())
            .expect("UUID metadata is a valid HTTP header");
        request.headers_mut().insert(REQUEST_META_HEADER, metadata);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_keeps_replay_case_and_task_and_generates_a_new_operation() {
        if option_env!("BRZ_REPLAY_TIMER_SOCKET").is_none() {
            return;
        }
        use brz_ctx::ContextId;
        use brz_replay::context::{for_case, process};

        let case = ContextId::new_v4();
        let context = for_case(&Context::request(), case.to_string().as_bytes()).unwrap();
        assert_ne!(context.request_id(), Some(case));
        let metadata = |context: &Context| {
            let mut request =
                reqwest::Request::new(Method::GET, "http://localhost/".parse().unwrap());
            attach_metadata(&mut request, Some(context));
            request.headers().get(REQUEST_META_HEADER).map(|value| {
                value
                    .to_str()
                    .unwrap()
                    .split_ascii_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
        };
        let first = metadata(&context).unwrap();
        let second = metadata(&context).unwrap();
        assert_eq!(first[0], case.to_string());
        assert_eq!(first[1], context.task_id().unwrap().to_string());
        assert_eq!(first[..2], second[..2]);
        assert_ne!(first[2], second[2]);
        assert!(metadata(&Context::request()).is_none());
        assert_eq!(metadata(&process()).unwrap()[0], "-");
    }
}
