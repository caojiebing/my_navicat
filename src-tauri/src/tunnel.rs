use crate::{
    dataset::invalid,
    model::{ConnectionConfig, Result},
};
use serde::{Deserialize, Serialize};
use std::process::Stdio;
use tokio::{net::TcpListener, process::Command, task::JoinSet};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Ssh {
    pub host: String,
    pub user: String,
    pub port: u16,
}

impl Ssh {
    pub fn validate(&self, target: &str) -> Result<()> {
        for name in [&self.host, &self.user, target] {
            if name.is_empty()
                || name.starts_with('-')
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
            {
                return Err(invalid(
                    "SSH 用户、主机及数据库主机仅支持字母、数字、点、下划线和连字符",
                ));
            }
        }
        if self.port == 0 {
            return Err(invalid("SSH 端口无效"));
        }
        Ok(())
    }
}

pub struct Tunnel(tokio::task::JoinHandle<()>);
impl Drop for Tunnel {
    fn drop(&mut self) {
        self.0.abort()
    }
}

// The listener stays owned by the session. Dropping its JoinSet closes each
// stream and its dedicated non-interactive OpenSSH process.
pub async fn start(config: &mut ConnectionConfig) -> Result<Option<Tunnel>> {
    let Some(ssh) = config.ssh.clone() else {
        return Ok(None);
    };
    ssh.validate(&config.host)?;
    let exe = std::path::PathBuf::from(
        std::env::var_os("SystemRoot").ok_or_else(|| invalid("需要 Windows OpenSSH"))?,
    )
    .join("System32/OpenSSH/ssh.exe");
    if !exe.is_file() {
        return Err(invalid("未安装 Windows OpenSSH 客户端"));
    }
    let endpoint = format!("{}:{}", config.host, config.port);
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(crate::export::file_error)?;
    config.port = listener
        .local_addr()
        .map_err(crate::export::file_error)?
        .port();
    config.host = "127.0.0.1".to_owned();
    Ok(Some(Tunnel(tokio::spawn(async move {
        let mut workers = JoinSet::new();
        loop {
            tokio::select! {
                _=workers.join_next(), if !workers.is_empty()=>{},
                accepted=listener.accept()=>{
                    let Ok((stream,_))=accepted else{break};
                    if workers.len()>=24 {continue}
                    let mut cmd=Command::new(&exe);
                    #[cfg(windows)]
                    cmd.creation_flags(0x08000000);
                    cmd.args(["-F","none","-T","-o","BatchMode=yes","-o","StrictHostKeyChecking=yes","-o","ForwardAgent=no","-o","ServerAliveInterval=30","-p",&ssh.port.to_string(),"-l",&ssh.user,"-W",&endpoint,&ssh.host])
                        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
                    let Ok(mut child)=cmd.spawn() else{continue};
                    workers.spawn(async move{
                        let (mut r,mut w)=stream.into_split();
                        let (Some(mut input),Some(mut output))=(child.stdin.take(),child.stdout.take()) else{return};
                        tokio::select!{
                            _=tokio::io::copy(&mut r,&mut input)=>{},
                            _=tokio::io::copy(&mut output,&mut w)=>{},
                            _=child.wait()=>{},
                        }
                    });
                }
            }
        }
    }))))
}

#[test]
fn rejects_bad_tunnel_inputs() {
    let ssh = Ssh {
        host: "bastion.example".into(),
        port: 22,
        user: "dev".into(),
    };
    assert!(ssh.validate("db.internal").is_ok());
    assert!(ssh.validate("db:123").is_err());
    assert!(ssh.validate("-bad").is_err());
}
