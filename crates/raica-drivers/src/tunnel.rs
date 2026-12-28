use std::{
    net::{Ipv4Addr, TcpListener},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use raica_domain::{ConnectionProfile, Dialect, Error, Refusal, Result, SshFault, SshTunnel};
use tokio::{
    io::{AsyncBufReadExt as _, AsyncRead, AsyncReadExt as _, AsyncWriteExt as _, BufReader},
    net::TcpStream,
    process::{Child, Command},
    task::JoinHandle,
    time::{sleep, timeout},
};

use crate::runtime::on_runtime;

const MARKER: &str = "raica-tunnel-ready:";
const SETUP_TIMEOUT: Duration = Duration::from_secs(20);
const REACH_TIMEOUT: Duration = Duration::from_secs(10);
const LAST_WORDS: Duration = Duration::from_secs(1);
const STDERR_KEPT: usize = 8192;
const SSL_REQUEST: [u8; 8] = [0, 0, 0, 8, 4, 210, 22, 47];

struct Running {
    child: Child,
    port: u16,
    stderr: Arc<Mutex<String>>,
}

#[derive(Default)]
struct Live {
    running: Option<Running>,
    closed: bool,
}

pub(crate) struct Forward {
    ssh: PathBuf,
    settings: SshTunnel,
    host: String,
    port: u16,
    live: Mutex<Live>,
    starting: tokio::sync::Mutex<()>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn failed(detail: String, command: Option<String>) -> Error {
    Error::Refused(Refusal::SshTunnel { detail, command })
}

fn quoted(value: &str) -> String {
    if value.contains([' ', '\'']) {
        format!("'{}'", value.replace('\'', "'\\''"))
    } else {
        value.into()
    }
}

fn run_once(settings: &SshTunnel, stderr: &str) -> Option<String> {
    let changed = stderr.contains("IDENTIFICATION HAS CHANGED");
    if stderr.contains("Host key verification failed") && !changed {
        let port = settings
            .port
            .map(|port| format!("-p {port} "))
            .unwrap_or_default();
        let user = match settings.user.as_str() {
            "" => String::new(),
            user => format!("{}@", quoted(user)),
        };
        return Some(format!("ssh {port}{user}{}", settings.host));
    }
    stderr
        .contains("Permission denied")
        .then(|| match settings.key_path.as_str() {
            "" => "ssh-add".into(),
            key => format!("ssh-add {}", quoted(key)),
        })
}

fn arguments(settings: &SshTunnel, local: u16, host: &str, port: u16, owner: u32) -> Vec<String> {
    let target = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    let mut arguments: Vec<String> = ["-N", "-T"].map(String::from).into();
    for option in [
        "ExitOnForwardFailure=yes".into(),
        "BatchMode=yes".into(),
        "ControlMaster=no".into(),
        "ControlPath=none".into(),
        "ServerAliveInterval=15".into(),
        "StrictHostKeyChecking=yes".into(),
        "IgnoreUnknown=ForkAfterAuthentication".into(),
        "ForkAfterAuthentication=no".into(),
        "RemoteCommand=none".into(),
        "PermitLocalCommand=yes".into(),
        format!("LocalCommand=echo {MARKER}{owner}"),
    ] {
        arguments.extend(["-o".into(), option]);
    }
    arguments.extend(["-L".into(), format!("127.0.0.1:{local}:{target}:{port}")]);
    if let Some(port) = settings.port {
        arguments.extend(["-p".into(), port.to_string()]);
    }
    if !settings.user.is_empty() {
        arguments.extend(["-l".into(), settings.user.clone()]);
    }
    if !settings.key_path.is_empty() {
        arguments.extend(["-i".into(), settings.key_path.clone()]);
    }
    arguments.extend(["--".into(), settings.host.clone()]);
    arguments
}

async fn keep(stream: impl AsyncRead + Unpin, kept: Arc<Mutex<String>>) {
    let mut lines = BufReader::new(stream).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let mut kept = locked(&kept);
        if kept.len() < STDERR_KEPT {
            kept.push_str(line.trim_end());
            kept.push('\n');
        }
    }
}

fn free_port() -> std::io::Result<u16> {
    Ok(TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
        .local_addr()?
        .port())
}

impl Forward {
    pub fn of(ssh: &Path, profile: &ConnectionProfile) -> Result<Option<Self>> {
        let Some(settings) = profile.ssh.clone() else {
            return Ok(None);
        };
        let refused = |fault| Error::Refused(Refusal::SshSettings(fault));
        settings.check().map_err(refused)?;
        let host = match profile.host.trim() {
            "" => "localhost",
            host => host,
        };
        if host.starts_with('/') {
            return Err(refused(SshFault::SocketTarget));
        }
        Ok(Some(Self {
            ssh: ssh.into(),
            settings,
            host: host.into(),
            port: profile
                .port
                .or(profile.engine.default_port())
                .unwrap_or_default(),
            live: Mutex::new(Live::default()),
            starting: tokio::sync::Mutex::new(()),
        }))
    }

    pub async fn port(&self) -> Result<u16> {
        let _starting = self.starting.lock().await;
        if let Some(port) = self.alive()? {
            return Ok(port);
        }
        let running = self.start().await?;
        let port = running.port;
        let mut live = locked(&self.live);
        if live.closed {
            return Err(Error::Refused(Refusal::Disconnected));
        }
        live.running = Some(running);
        Ok(port)
    }

    fn alive(&self) -> Result<Option<u16>> {
        let mut live = locked(&self.live);
        if live.closed {
            return Err(Error::Refused(Refusal::Disconnected));
        }
        let port = live.running.as_mut().and_then(|running| {
            matches!(running.child.try_wait(), Ok(None)).then_some(running.port)
        });
        if port.is_none() {
            live.running = None;
        }
        Ok(port)
    }

    pub fn reset(&self) {
        locked(&self.live).running = None;
    }

    pub fn close(&self) {
        let mut live = locked(&self.live);
        live.closed = true;
        live.running = None;
    }

    async fn start(&self) -> Result<Running> {
        let port = free_port().map_err(|error| failed(error.to_string(), None))?;
        let owner = std::process::id();
        let mut child = Command::new(&self.ssh)
            .args(arguments(
                &self.settings,
                port,
                &self.host,
                self.port,
                owner,
            ))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| {
                let program = self.ssh.display();
                failed(format!("could not run {program}: {error}"), None)
            })?;
        let stderr = Arc::new(Mutex::new(String::new()));
        let drain: Option<JoinHandle<()>> = child
            .stderr
            .take()
            .map(|stream| tokio::spawn(keep(stream, stderr.clone())));
        let stdout = child.stdout.take();
        let announced = async {
            let Some(stdout) = stdout else {
                return false;
            };
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if line.contains(MARKER) {
                    return true;
                }
            }
            false
        };
        let ready = timeout(SETUP_TIMEOUT, announced).await;
        if ready == Ok(true) && matches!(child.try_wait(), Ok(None)) {
            return Ok(Running {
                child,
                port,
                stderr,
            });
        }
        if ready.is_err() {
            let _ = child.start_kill();
        }
        let _ = timeout(LAST_WORDS, child.wait()).await;
        if let Some(drain) = drain {
            let _ = timeout(LAST_WORDS, drain).await;
        }
        let said = locked(&stderr).trim().to_string();
        let command = run_once(&self.settings, &said);
        let detail = match ready {
            Err(_) => format!("no answer within {} s\n{said}", SETUP_TIMEOUT.as_secs()),
            Ok(_) if said.is_empty() => "ssh ended without a message".into(),
            Ok(_) => said,
        };
        Err(failed(detail.trim().to_string(), command))
    }

    fn unreachable(&self, detail: String) -> Error {
        Error::Refused(Refusal::SshTarget {
            target: format!("{}:{}", self.host, self.port),
            detail,
        })
    }

    async fn refused_channel(&self) -> Option<String> {
        let stderr = locked(&self.live)
            .running
            .as_ref()
            .map(|running| running.stderr.clone())?;
        for _ in 0..10 {
            let said: Vec<String> = locked(&stderr)
                .lines()
                .filter(|line| line.contains("open failed"))
                .map(str::to_string)
                .collect();
            if !said.is_empty() {
                return Some(said.join("\n"));
            }
            sleep(Duration::from_millis(50)).await;
        }
        None
    }

    pub async fn explain(&self, error: Error) -> Error {
        match self.refused_channel().await {
            Some(detail) => self.unreachable(detail),
            None => error,
        }
    }

    async fn reach(&self, dialect: Dialect) -> Result<()> {
        let port = self.port().await?;
        let answered = if matches!(dialect, Dialect::Oracle | Dialect::Mongo | Dialect::Redis) {
            let connected = timeout(
                REACH_TIMEOUT,
                TcpStream::connect((Ipv4Addr::LOCALHOST, port)),
            )
            .await;
            match connected {
                Ok(Ok(_)) => {
                    if let Some(detail) = self.refused_channel().await {
                        return Err(self.unreachable(detail));
                    }
                    return Ok(());
                }
                _ => false,
            }
        } else {
            let server_speaks_first = match dialect {
                Dialect::Postgres => false,
                Dialect::Mysql | Dialect::Sqlite => true,
                Dialect::Oracle | Dialect::Mongo | Dialect::Redis => unreachable!(),
            };
            let answered = timeout(REACH_TIMEOUT, async {
                let mut socket = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await?;
                if !server_speaks_first {
                    socket.write_all(&SSL_REQUEST).await?;
                }
                socket.read_exact(&mut [0]).await
            })
            .await;
            matches!(answered, Ok(Ok(_)))
        };
        if answered {
            return Ok(());
        }
        let detail = self.refused_channel().await;
        Err(self.unreachable(detail.unwrap_or_else(|| "no answer from the database port".into())))
    }
}

pub(crate) async fn probe(ssh: &Path, profile: &ConnectionProfile) -> Result<()> {
    let forward = Forward::of(ssh, profile)?
        .ok_or(Error::Refused(Refusal::SshSettings(SshFault::MissingHost)))?;
    let dialect = profile.engine.dialect();
    on_runtime(async move { forward.reach(dialect).await }).await
}

struct Listed {
    process: u32,
    parent: u32,
    owner: u32,
}

fn listed(listing: &str) -> impl Iterator<Item = Listed> {
    listing.lines().filter_map(|line| {
        let mut fields = line.split_whitespace();
        let process = fields.next()?.parse().ok()?;
        let parent = fields.next()?.parse().ok()?;
        if !fields.next()?.ends_with("ssh") {
            return None;
        }
        let (_, marked) = line.split_once(&format!("LocalCommand=echo {MARKER}"))?;
        let owner = marked.split_whitespace().next()?.parse().ok()?;
        Some(Listed {
            process,
            parent,
            owner,
        })
    })
}

fn stop(wanted: impl Fn(&Listed) -> bool) {
    let listing = std::process::Command::new("ps")
        .args(["-A", "-ww", "-o", "pid=,ppid=,args="])
        .output();
    let Ok(listing) = listing else {
        return;
    };
    let doomed: Vec<String> = listed(&String::from_utf8_lossy(&listing.stdout))
        .filter(|tunnel| wanted(tunnel))
        .map(|tunnel| tunnel.process.to_string())
        .collect();
    if !doomed.is_empty() {
        let _ = std::process::Command::new("kill").args(doomed).status();
    }
}

pub fn sweep_orphaned_tunnels() {
    stop(|tunnel| tunnel.parent != tunnel.owner);
}

pub fn close_own_tunnels() {
    let own = std::process::id();
    stop(|tunnel| tunnel.owner == own);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(port: Option<u16>, user: &str, key_path: &str) -> SshTunnel {
        SshTunnel {
            host: "bastion".into(),
            port,
            user: user.into(),
            key_path: key_path.into(),
        }
    }

    #[test]
    fn ssh_is_run_without_prompts_shared_sockets_or_option_like_hosts() {
        let arguments = arguments(
            &settings(Some(2222), "deploy", "~/.ssh/id"),
            6000,
            "::1",
            5432,
            42,
        );
        let line = arguments.join(" ");
        for wanted in [
            "-N",
            "ExitOnForwardFailure=yes",
            "BatchMode=yes",
            "ControlMaster=no",
            "ControlPath=none",
            "ServerAliveInterval=15",
            "-L 127.0.0.1:6000:[::1]:5432",
            "-p 2222",
            "-l deploy",
            "-i ~/.ssh/id",
        ] {
            assert!(line.contains(wanted), "{wanted}");
        }
        assert!(arguments.ends_with(&["--".into(), "bastion".into()]));
        assert!(!line.contains("StrictHostKeyChecking=no"));
    }

    #[test]
    fn the_command_to_run_once_depends_on_what_ssh_refused() {
        let settings = settings(Some(2222), "deploy", "/keys/my key");
        assert_eq!(
            run_once(&settings, "Host key verification failed."),
            Some("ssh -p 2222 deploy@bastion".into())
        );
        assert_eq!(
            run_once(&settings, "deploy@bastion: Permission denied (publickey)."),
            Some("ssh-add '/keys/my key'".into())
        );
        assert_eq!(
            run_once(
                &settings,
                "REMOTE HOST IDENTIFICATION HAS CHANGED\nHost key verification failed."
            ),
            None
        );
        assert_eq!(run_once(&settings, "Connection refused"), None);
    }

    #[test]
    fn only_processes_carrying_the_marker_are_recognised_as_tunnels() {
        let listing = "
            10     1 /usr/bin/ssh -N -o LocalCommand=echo raica-tunnel-ready:7 -- bastion
            11    7 ssh -N -o LocalCommand=echo raica-tunnel-ready:7 -L 127.0.0.1:1:db:2 -- bastion
            12     1 /usr/bin/ssh -N -L 127.0.0.1:1:db:2 bastion
            13     1 grep LocalCommand=echo raica-tunnel-ready:7
        ";
        let found: Vec<(u32, bool)> = listed(listing)
            .map(|tunnel| (tunnel.process, tunnel.parent != tunnel.owner))
            .collect();
        assert_eq!(found, [(10, true), (11, false)]);
    }
}
