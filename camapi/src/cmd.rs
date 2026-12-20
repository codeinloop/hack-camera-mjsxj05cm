//! Rodar um programa da câmera (mortoxc, sh) com prazo: se ele travar, a API não trava junto.

use std::io::Read;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub struct Output {
    pub success: bool,
    pub stdout: String,
}

/// Roda e captura o stdout. `None` se não deu para iniciar ou se passou do prazo (nesse caso
/// o processo é morto). Só para programas que terminam e não deixam nada rodando em segundo
/// plano: o stdout é lido até o fim, e um filho que herde o pipe seguraria a leitura.
pub fn run(program: &str, args: &[&str], timeout: Duration) -> Option<Output> {
    let mut child = command(program, args).stdout(Stdio::piped()).spawn().ok()?;
    let status = wait_with_timeout(&mut child, timeout)?;
    let mut stdout = String::new();
    child.stdout.take()?.read_to_string(&mut stdout).ok()?;
    Some(Output {
        success: status.success(),
        stdout,
    })
}

/// Roda sem capturar nada (stdin, stdout e stderr em /dev/null). Serve para um `sh -c '... &'`
/// que deixa um daemon rodando: sem pipe, não há o que o daemon herdar.
/// `Some(sucesso)`, ou `None` se não iniciou ou passou do prazo.
pub fn run_quiet(program: &str, args: &[&str], timeout: Duration) -> Option<bool> {
    let mut child = command(program, args).stdout(Stdio::null()).spawn().ok()?;
    wait_with_timeout(&mut child, timeout).map(|s| s.success())
}

fn command(program: &str, args: &[&str]) -> Command {
    let mut cmd = Command::new(program);
    cmd.args(args).stdin(Stdio::null()).stderr(Stdio::null());
    cmd
}

fn wait_with_timeout(child: &mut Child, timeout: Duration) -> Option<ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}
