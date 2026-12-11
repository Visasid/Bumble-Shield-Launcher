use std::time::Duration;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::timeout,
};

use super::AccountError;

pub(super) const PATH: &str = "/auth/callback";

pub(super) struct Attempt {
    pub callback: String,
    pub state: String,
    pub verifier: String,
    pub challenge: String,
    listener: TcpListener,
}

impl Attempt {
    pub async fn bind() -> Result<Self, AccountError> {
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|_| AccountError::Callback)?;
        let address = listener.local_addr().map_err(|_| AccountError::Callback)?;
        let state = random_urlsafe()?;
        let verifier = random_urlsafe()?;
        let challenge = challenge(&verifier);
        Ok(Self {
            callback: format!("http://{address}{PATH}"),
            state,
            verifier,
            challenge,
            listener,
        })
    }

    pub fn into_exchange(self) -> (String, String) {
        (self.callback, self.verifier)
    }

    pub async fn receive(&self) -> Result<String, AccountError> {
        let host = self
            .listener
            .local_addr()
            .map_err(|_| AccountError::Callback)?
            .to_string();
        loop {
            let (mut socket, _) = self
                .listener
                .accept()
                .await
                .map_err(|_| AccountError::Callback)?;
            let outcome = timeout(
                Duration::from_secs(2),
                read(&mut socket, &host, &self.state),
            )
            .await
            .unwrap_or(Outcome::Invalid);
            let (status, message) = match &outcome {
                Outcome::Code(_) => ("200 OK", "Код получен. Вернитесь в Bumble Shield Launcher."),
                Outcome::Denied => ("200 OK", "Вход отменён. Можно закрыть вкладку."),
                Outcome::Invalid => (
                    "400 Bad Request",
                    "Этот запрос не относится к текущей попытке входа.",
                ),
            };
            let body = format!("<!doctype html><html lang=\"ru\"><meta charset=\"utf-8\"><title>Bumble Shield Launcher</title><p>{message}</p></html>");
            let response = format!("HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Security-Policy: default-src 'none'; frame-ancestors 'none'\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len());
            let _ = timeout(
                Duration::from_secs(2),
                socket.write_all(response.as_bytes()),
            )
            .await;
            match outcome {
                Outcome::Code(code) => return Ok(code),
                Outcome::Denied => return Err(AccountError::Denied),
                Outcome::Invalid => {}
            }
        }
    }
}

fn random_urlsafe() -> Result<String, AccountError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| AccountError::Callback)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

async fn read(socket: &mut TcpStream, host: &str, state: &str) -> Outcome {
    let mut input = [0u8; 8192];
    let mut size = 0;
    while size < input.len() {
        let Ok(read) = socket.read(&mut input[size..]).await else {
            break;
        };
        if read == 0 {
            break;
        }
        size += read;
        if input[..size].windows(4).any(|bytes| bytes == b"\r\n\r\n") {
            return parse(&input[..size], host, state);
        }
    }
    Outcome::Invalid
}

#[derive(Debug, PartialEq)]
enum Outcome {
    Code(String),
    Denied,
    Invalid,
}

fn parse(input: &[u8], host: &str, expected_state: &str) -> Outcome {
    let mut headers = [httparse::EMPTY_HEADER; 32];
    let mut request = httparse::Request::new(&mut headers);
    if !matches!(request.parse(input), Ok(httparse::Status::Complete(_)))
        || request.method != Some("GET")
    {
        return Outcome::Invalid;
    }
    let mut hosts = request
        .headers
        .iter()
        .filter(|header| header.name.eq_ignore_ascii_case("host"));
    if hosts.next().map(|header| header.value) != Some(host.as_bytes()) || hosts.next().is_some() {
        return Outcome::Invalid;
    }
    let Some((path, query)) = request.path.and_then(|target| target.split_once('?')) else {
        return Outcome::Invalid;
    };
    if path != PATH || query.contains('#') {
        return Outcome::Invalid;
    }
    let mut state = None;
    let mut code = None;
    let mut error = None;
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        let field = match key.as_ref() {
            "state" => &mut state,
            "code" => &mut code,
            "error" => &mut error,
            _ => continue,
        };
        if field.replace(value).is_some() {
            return Outcome::Invalid;
        }
    }
    if state.as_deref() != Some(expected_state) {
        return Outcome::Invalid;
    }
    match (code, error.as_deref()) {
        (Some(code), None)
            if !code.is_empty()
                && code.len() <= 512
                && code.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'~')
                }) =>
        {
            Outcome::Code(code.into_owned())
        }
        (None, Some("access_denied")) => Outcome::Denied,
        _ => Outcome::Invalid,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_s256_and_accepts_only_a_matching_callback() {
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        let host = "127.0.0.1:49152";
        let result = |query: &str| {
            parse(
                format!("GET {PATH}?{query} HTTP/1.1\r\nHost: {host}\r\n\r\n").as_bytes(),
                host,
                "proof",
            )
        };
        assert_eq!(
            result("code=test_code&state=proof"),
            Outcome::Code("test_code".into())
        );
        assert_eq!(result("error=access_denied&state=proof"), Outcome::Denied);
        for query in [
            "code=test&state=other",
            "error=access_denied",
            "code=test&state=proof&state=proof",
            "code=test&state=proof&error=access_denied",
            "code=%0D%0A&state=proof",
        ] {
            assert_eq!(result(query), Outcome::Invalid);
        }
    }

    #[tokio::test]
    async fn ignores_unrelated_requests_and_releases_the_loopback_port() {
        let attempt = Attempt::bind().await.unwrap();
        let address = attempt.listener.local_addr().unwrap();
        let state = attempt.state.clone();
        let browser = tokio::spawn(async move {
            for (query, expected) in [
                ("code=irrelevant&state=wrong".to_owned(), "HTTP/1.1 400"),
                (format!("code=fictional_code&state={state}"), "HTTP/1.1 200"),
            ] {
                let mut stream = TcpStream::connect(address).await.unwrap();
                stream
                    .write_all(
                        format!("GET {PATH}?{query} HTTP/1.1\r\nHost: {address}\r\n\r\n")
                            .as_bytes(),
                    )
                    .await
                    .unwrap();
                let mut response = String::new();
                stream.read_to_string(&mut response).await.unwrap();
                assert!(response.starts_with(expected));
                assert!(!response.contains("fictional_code"));
            }
        });
        let code = timeout(Duration::from_secs(5), attempt.receive())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(code, "fictional_code");
        let (callback, verifier) = attempt.into_exchange();
        assert_eq!(callback, format!("http://{address}{PATH}"));
        assert_eq!(verifier.len(), 43);
        browser.await.unwrap();
        assert!(TcpStream::connect(address).await.is_err());
    }

    #[test]
    fn rejects_a_wrong_host_or_path() {
        let host = "127.0.0.1:49152";
        for (target, authority) in [
            ("/favicon.ico?code=demo&state=proof", host),
            ("/auth/callback?code=demo&state=proof", "other.test:49152"),
            (
                "http://other.test/auth/callback?code=demo&state=proof",
                host,
            ),
        ] {
            let input = format!("GET {target} HTTP/1.1\r\nHost: {authority}\r\n\r\n");
            assert_eq!(parse(input.as_bytes(), host, "proof"), Outcome::Invalid);
        }
    }
}
