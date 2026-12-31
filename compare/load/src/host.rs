//! The operator of a server: who opens the slots of an evening, or a company. Of a Skelpy server it is the commands of
//! the server itself, `call`, run on its log from this machine; of the other stacks a window that says a key.

use crate::window::{Answer, Arg, Device, Operator, Target, Window};
use tokio::process::Command;

/// The operator of a server.
pub enum Host {
    /// The commands of a server of Skelpy.
    Commands(Target),
    /// A window that said the key.
    Window(Box<Window>),
}

impl Host {
    /// The operator of a server, reached.
    ///
    /// # Errors
    /// A server that does not answer its operator's window.
    pub async fn open(target: &Target, device: &Device) -> Result<Host, String> {
        match target.operator {
            Operator::Server { .. } => Ok(Host::Commands(target.clone())),
            Operator::Key(_) => Ok(Host::Window(Box::new(Window::open(target, device, true).await?))),
        }
    }

    /// A call of the operator, and its answer.
    ///
    /// # Errors
    /// A server that does not answer.
    pub async fn call(&mut self, name: &str, args: &[(&str, Arg)]) -> Result<Answer, String> {
        let target = match self {
            Host::Window(window) => return window.call(name, args).await,
            Host::Commands(target) => target,
        };
        let Operator::Server { server, data } = &target.operator else { return Err("no server to command".into()) };
        let words = args.iter().map(|(_, arg)| match arg {
            Arg::Id(text) | Arg::Text(text) => text.clone(),
            Arg::Int(n) => n.to_string(),
        });
        let ran = Command::new(server)
            .arg("call")
            .arg(name)
            .args(words)
            .env("SKELPY_DATA", data)
            .output()
            .await
            .map_err(|err| format!("{}: {err}", server.display()))?;
        let (out, err) = (String::from_utf8_lossy(&ran.stdout), String::from_utf8_lossy(&ran.stderr));
        match ran.status.code() {
            // `ok`, and what the effect gave on the lines after.
            Some(0) => {
                let given = out.trim().strip_prefix("ok").map(str::trim).filter(|given| !given.is_empty());
                Ok(Answer::Ok(given.map(str::to_string)))
            }
            // What the program refused it with, said where the command says what went wrong.
            Some(1) => Ok(Answer::Reject(err.trim().to_string())),
            _ => Err(format!("{name}: {}", err.trim())),
        }
    }
}
