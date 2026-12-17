//! Remote command execution.

use russh::ChannelMsg;
use tokio_util::sync::CancellationToken;

use crate::{SshError, SshSession};

/// Output past this is dropped: the target is untrusted and could flood us.
const MAX_OUTPUT: usize = 4 * 1024 * 1024;

/// A streamed line longer than this is discarded instead of buffered forever.
const MAX_LINE: usize = 64 * 1024;

/// Collected result of a remote command.
#[derive(Debug, Default)]
pub struct ExecOutput {
    pub status: u32,
    pub stdout: String,
    pub stderr: String,
}

impl SshSession {
    /// Runs `command` through the remote shell and collects its output.
    pub async fn exec(&self, command: &str) -> Result<ExecOutput, SshError> {
        let mut channel = self.handle().channel_open_session().await?;
        channel.exec(true, command).await?;

        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut status = None;
        while let Some(msg) = channel.wait().await {
            match msg {
                ChannelMsg::Data { data } => push_capped(&mut stdout, &data),
                ChannelMsg::ExtendedData { data, .. } => push_capped(&mut stderr, &data),
                ChannelMsg::ExitStatus { exit_status } => status = Some(exit_status),
                ChannelMsg::Close => break,
                _ => {}
            }
        }

        Ok(ExecOutput {
            // No exit status means the channel died (signal, dropped link).
            status: status.unwrap_or(u32::MAX),
            stdout: String::from_utf8_lossy(&stdout).into_owned(),
            stderr: String::from_utf8_lossy(&stderr).into_owned(),
        })
    }

    /// Runs `command` and fails unless it exits with status 0.
    pub async fn exec_ok(&self, command: &str) -> Result<String, SshError> {
        let out = self.exec(command).await?;
        if out.status != 0 {
            return Err(SshError::Remote {
                status: out.status,
                stderr: out.stderr.trim().to_owned(),
            });
        }
        Ok(out.stdout)
    }
}

impl SshSession {
    /// Runs a long-lived `command`, handing each stdout line to `on_line`
    /// until the command exits or `cancel` fires.
    pub async fn exec_lines(
        &self,
        command: &str,
        cancel: &CancellationToken,
        mut on_line: impl FnMut(&str),
    ) -> Result<(), SshError> {
        let mut channel = self.handle().channel_open_session().await?;
        channel.exec(true, command).await?;

        let mut line = Vec::new();
        let mut overflow = false;
        loop {
            let msg = tokio::select! {
                () = cancel.cancelled() => {
                    // Closing stdout makes the remote loop die on its next write.
                    let _ = channel.close().await;
                    return Err(SshError::Cancelled);
                }
                msg = channel.wait() => msg,
            };
            match msg {
                Some(ChannelMsg::Data { data }) => {
                    for b in data.iter() {
                        if *b == b'\n' {
                            if !overflow {
                                on_line(&String::from_utf8_lossy(&line));
                            }
                            line.clear();
                            overflow = false;
                        } else if line.len() < MAX_LINE {
                            line.push(*b);
                        } else {
                            overflow = true;
                        }
                    }
                }
                Some(ChannelMsg::Close) | None => return Ok(()),
                Some(_) => {}
            }
        }
    }
}

fn push_capped(buf: &mut Vec<u8>, data: &[u8]) {
    let room = MAX_OUTPUT.saturating_sub(buf.len());
    buf.extend_from_slice(data.get(..room.min(data.len())).unwrap_or_default());
}

/// Quotes `s` as one POSIX shell word.
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_survives_quotes() {
        assert_eq!(sh_quote("a b"), "'a b'");
        assert_eq!(sh_quote("it's"), r"'it'\''s'");
        assert_eq!(sh_quote("$(rm -rf ~)"), "'$(rm -rf ~)'");
    }
}
