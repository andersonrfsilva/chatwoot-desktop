use super::{AsyncRead, AsyncWrite, Duration, End, Event, HEARTBEAT, Instant, WebSocketStream, drive};
use std::{hash::{BuildHasher, RandomState}, time::SystemTime};
use tokio::time::{sleep, sleep_until};

// Monotonic time may pause in suspend; wall time may move backwards.
pub(super) struct Deadline {
    monotonic: Instant,
    wall: SystemTime,
}

impl Deadline {
    pub(super) fn new(limit: Duration) -> Self {
        Self { monotonic: Instant::now() + limit, wall: SystemTime::now() + limit }
    }

    pub(super) fn expired(&self) -> bool {
        Instant::now() >= self.monotonic || SystemTime::now() >= self.wall
    }

    pub(super) async fn wait(&self) {
        while !self.expired() {
            sleep_until(self.monotonic.min(Instant::now() + Duration::from_secs(1))).await;
        }
    }
}

pub(super) async fn run<S, F>(
    account_id: u64, identifier: &str, mut emit: impl FnMut(Event) -> bool,
    mut connect: impl FnMut() -> F,
) where
    S: AsyncRead + AsyncWrite + Unpin,
    F: Future<Output = Result<WebSocketStream<S>, End>>,
{
    let mut ceiling_ms = 1000u64;
    loop {
        let mut confirmed = None;
        let end = match connect().await {
            Ok(socket) => drive(socket, account_id, identifier, |event| {
                if matches!(event, Event::Online) { confirmed = Some(Instant::now()); }
                emit(event)
            }).await,
            Err(end) => end,
        };
        match end {
            End::Silent => return,
            End::Rejected => { emit(Event::Rejected); return; }
            End::Stop => { emit(Event::Offline); return; }
            End::Retry if !emit(Event::Offline) => return,
            End::Retry => {},
        }
        // A confirmation followed immediately by EOF must not defeat backoff.
        if confirmed.is_some_and(|start| start.elapsed() > HEARTBEAT) { ceiling_ms = 1000; }
        let half = ceiling_ms / 2;
        let jitter = RandomState::new().hash_one(ceiling_ms) % half;
        sleep(Duration::from_millis(half + jitter)).await;
        ceiling_ms = (ceiling_ms * 2).min(30_000);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::SinkExt;
    use tokio::io::duplex;
    use tokio_tungstenite::tungstenite::{Message, protocol::Role};

    #[tokio::test(start_paused = true)]
    async fn recovery_cancel_during_backoff_drops_the_only_worker() {
        let mut attempts = 0;
        let result = tokio::time::timeout(Duration::from_millis(100), run(11, "room", |_| true, || {
            attempts += 1;
            std::future::ready(Err::<WebSocketStream<tokio::io::DuplexStream>, _>(End::Retry))
        })).await;
        assert!(result.is_err());
        sleep(Duration::from_secs(31)).await;
        assert_eq!(attempts, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn recovery_suspend_expires_even_with_monotonic_time_paused() {
        let mut deadline = Deadline::new(HEARTBEAT);
        deadline.wall = SystemTime::now() - Duration::from_secs(1);
        deadline.wait().await;
        assert!(Instant::now() < deadline.monotonic);
        let resumed = Deadline::new(HEARTBEAT);
        assert!(!resumed.expired());
        resumed.wait().await;
        assert!(Instant::now() >= resumed.monotonic);
    }

    #[tokio::test(start_paused = true)]
    async fn recovery_socket_only_drop_retries_until_resubscribed_then_stops_on_rejection() {
        let mut attempts = Vec::new();
        let mut events = Vec::new();
        run(11, "room", |event| { events.push(event); true }, || {
            attempts.push(Instant::now());
            let attempt = attempts.len();
            async move {
                if (2..=8).contains(&attempt) { return Err(End::Retry); }
                assert!(attempt <= 9);
                let (client, server) = duplex(4096);
                let mut server = WebSocketStream::from_raw_socket(server, Role::Server, None).await;
                tokio::spawn(async move {
                    server.send(Message::text(r#"{"type":"welcome"}"#)).await.unwrap();
                    server.send(Message::text(r#"{"type":"confirm_subscription","identifier":"room"}"#)).await.unwrap();
                    sleep(Duration::from_millis(50)).await;
                    if attempt == 9 {
                        server.send(Message::text(r#"{"type":"disconnect","reason":"unauthorized"}"#)).await.unwrap();
                    }
                });
                Ok(WebSocketStream::from_raw_socket(client, Role::Client, None).await)
            }
        }).await;
        assert!(matches!(events.as_slice(), [Event::Online, Event::Offline, .., Event::Online, Event::Rejected]));
        for (pair, ceiling) in attempts.windows(2).zip([1, 2, 4, 8, 16, 30, 30, 30]) {
            let elapsed = pair[1] - pair[0];
            assert!(elapsed >= Duration::from_millis(500 * ceiling));
            assert!(elapsed <= Duration::from_millis(1000 * ceiling + 51));
        }
    }
}
