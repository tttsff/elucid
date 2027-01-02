use crate::{
    AdapterEvent, BoxFuture, InboundMessage, MessagingAdapter, OutboundMessage, PlatformSettings,
    redact_error, split_message,
};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

pub struct IrcAdapter {
    server: String,
    nick: String,
    channel: String,
    password: Option<String>,
    outbound: std::sync::Mutex<Option<UnboundedSender<String>>>,
    receiver: tokio::sync::Mutex<Option<UnboundedReceiver<String>>>,
}

impl IrcAdapter {
    pub fn new(settings: &PlatformSettings) -> Result<Self, String> {
        let server = settings
            .get("server")
            .ok_or_else(|| "IRC requires a server in host:port form".to_owned())?
            .to_owned();
        if !server.contains(':') {
            return Err(
                "IRC server must include a port, for example irc.libera.chat:6667".to_owned(),
            );
        }
        let nick = settings
            .get("nick")
            .ok_or_else(|| "IRC requires a nickname".to_owned())?
            .split_whitespace()
            .collect::<String>();
        let channel = settings
            .get("channel")
            .ok_or_else(|| "IRC requires a channel".to_owned())?
            .split_whitespace()
            .collect::<String>();
        let (tx, rx) = unbounded_channel();
        Ok(Self {
            server,
            nick,
            channel,
            password: settings.get("password").map(str::to_owned),
            outbound: std::sync::Mutex::new(Some(tx)),
            receiver: tokio::sync::Mutex::new(Some(rx)),
        })
    }

    async fn run_connection(
        &self,
        reader: &mut BufReader<tokio::io::ReadHalf<TcpStream>>,
        writer: &mut tokio::io::WriteHalf<TcpStream>,
        receiver: &mut UnboundedReceiver<String>,
        events: &UnboundedSender<AdapterEvent>,
    ) -> Result<(), String> {
        let mut intro = String::new();
        if let Some(password) = &self.password {
            intro.push_str(&format!("PASS {password}\r\n"));
        }
        intro.push_str(&format!(
            "NICK {}\r\nUSER {} 0 * :Elucid agent\r\n",
            self.nick, self.nick
        ));
        writer
            .write_all(intro.as_bytes())
            .await
            .map_err(|error| error.to_string())?;
        writer.flush().await.map_err(|error| error.to_string())?;
        let mut joined = false;
        let mut line = String::new();
        loop {
            line.clear();
            tokio::select! {
                read = reader.read_line(&mut line) => {
                    let read = read.map_err(|error| error.to_string())?;
                    if read == 0 {
                        return Err("IRC connection closed".to_owned());
                    }
                    let current = line.trim_end_matches(['\r', '\n']).to_owned();
                    if current.starts_with("PING") {
                        let payload = current.trim_start_matches("PING").trim();
                        let response = format!("PONG {payload}\r\n");
                        let _ = writer.write_all(response.as_bytes()).await;
                        let _ = writer.flush().await;
                        continue;
                    }
                    if !joined && current.contains(" 001 ") {
                        let join = format!("JOIN {}\r\n", self.channel);
                        writer.write_all(join.as_bytes()).await.map_err(|error| error.to_string())?;
                        writer.flush().await.map_err(|error| error.to_string())?;
                        joined = true;
                        let _ = events.send(AdapterEvent::Connected(format!("IRC {} on {}", self.nick, self.server)));
                    }
                    if let Some(inbound) = parse_privmsg(&current, &self.channel, &self.nick) {
                        let _ = events.send(AdapterEvent::Message(inbound));
                    }
                }
                queued = receiver.recv() => {
                    let Some(queued) = queued else {
                        return Ok(());
                    };
                    writer.write_all(queued.as_bytes()).await.map_err(|error| error.to_string())?;
                    writer.flush().await.map_err(|error| error.to_string())?;
                }
            }
        }
    }
}

fn parse_privmsg(line: &str, channel: &str, self_nick: &str) -> Option<InboundMessage> {
    let index = line.find(" PRIVMSG ")?;
    let prefix = line[..index].trim_start_matches(':');
    let nick = prefix.split('!').next().unwrap_or(prefix);
    if nick.eq_ignore_ascii_case(self_nick) {
        return None;
    }
    let rest = &line[index + " PRIVMSG ".len()..];
    let (target, text) = rest.split_once(" :")?;
    if !target
        .split(',')
        .any(|item| item.eq_ignore_ascii_case(channel))
    {
        return None;
    }
    let text = text.trim().to_owned();
    if text.is_empty() {
        return None;
    }
    Some(InboundMessage {
        platform: "irc".to_owned(),
        conversation_id: channel.to_ascii_lowercase(),
        conversation_label: format!("IRC {channel}"),
        sender_id: nick.to_owned(),
        sender_name: nick.to_owned(),
        message_id: crate::now_ms().to_string(),
        text,
        attachments: Vec::new(),
    })
}

impl MessagingAdapter for IrcAdapter {
    fn platform(&self) -> &'static str {
        "irc"
    }

    fn run(&self, events: UnboundedSender<AdapterEvent>) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            let Some(mut receiver) = self.receiver.lock().await.take() else {
                return;
            };
            let mut backoff = Duration::from_secs(1);
            loop {
                if events.is_closed() {
                    break;
                }
                match TcpStream::connect(&self.server).await {
                    Ok(stream) => {
                        let (read_half, mut write_half) = tokio::io::split(stream);
                        let mut reader = BufReader::new(read_half);
                        match self
                            .run_connection(&mut reader, &mut write_half, &mut receiver, &events)
                            .await
                        {
                            Ok(()) => {
                                let _ = events.send(AdapterEvent::Disconnected(None));
                            }
                            Err(error) => {
                                let _ = events
                                    .send(AdapterEvent::Disconnected(Some(redact_error(error))));
                            }
                        }
                    }
                    Err(error) => {
                        let _ = events.send(AdapterEvent::Disconnected(Some(redact_error(error))));
                    }
                }
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(Duration::from_secs(30));
            }
        })
    }

    fn send(&self, message: OutboundMessage) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            let sender = self
                .outbound
                .lock()
                .ok()
                .and_then(|guard| guard.clone())
                .ok_or_else(|| "IRC adapter is not connected".to_owned())?;
            for line in message.text.lines() {
                if line.trim().is_empty() {
                    continue;
                }
                for chunk in split_message(line, 400) {
                    let clean = chunk.replace(['\r', '\n'], " ");
                    sender
                        .send(format!("PRIVMSG {} :{clean}\r\n", message.conversation_id))
                        .map_err(|_| "IRC adapter is not connected".to_owned())?;
                }
            }
            Ok(())
        })
    }
}
