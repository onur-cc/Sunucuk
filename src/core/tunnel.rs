//! Shares one local site on the internet through cloudflared or ngrok.
use crate::{app::App, i18n::t, packages, sites::Site, win};
use anyhow::{Context, Result, bail};
use regex::Regex;
use std::{io::{BufRead, BufReader, Read}, os::windows::process::CommandExt, process::{Child, Command, Stdio}, sync::mpsc, time::{Duration, Instant}};

pub struct Tunnel { child: Child, pub site: String, pub url: String }

impl Drop for Tunnel {
    fn drop(&mut self) {
        win::kill_tree(self.child.id());
        let _ = self.child.wait();
    }
}

pub fn find_url(line: &str) -> Option<String> {
    let re = Regex::new(r"https://[a-z0-9-]+(\.[a-z0-9-]+)*\.(trycloudflare\.com|ngrok(-free)?\.(app|dev|io))").ok()?;
    re.find(line).map(|m| m.as_str().to_string()).filter(|u| !u.starts_with("https://api."))
}

pub fn open(app: &App, site: &Site) -> Result<Tunnel> {
    let (tool, cf) = match packages::active(&app.packages, &app.config, "cloudflared") {
        Some(p) => (p, true),
        None => (packages::active(&app.packages, &app.config, "ngrok").context(t(
            "Paylaşım için Paketler'den Cloudflared veya ngrok kurun", "Install Cloudflared or ngrok from Packages to share"))?, false),
    };
    let (host, target) = (&site.host, format!("http://127.0.0.1:{}", app.config.ports.http));
    let mut c = Command::new(&tool.exe);
    if cf { c.args(["tunnel", "--no-autoupdate", "--url", &target, "--http-host-header", host]); }
    else { c.args(["http", &target, &format!("--host-header={host}"), "--log=stdout"]); }
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).creation_flags(win::NO_WINDOW).spawn()?;
    let (tx, rx) = mpsc::channel::<String>();
    let pipes: [Box<dyn Read + Send>; 2] = [Box::new(child.stdout.take().unwrap()), Box::new(child.stderr.take().unwrap())];
    for r in pipes {
        let tx = tx.clone();
        // Keeps draining after the URL is found, otherwise the tool would block on a full pipe.
        std::thread::spawn(move || for l in BufReader::new(r).lines().map_while(Result::ok) { let _ = tx.send(l); });
    }
    drop(tx);
    let mut tunnel = Tunnel { child, site: site.name.clone(), url: String::new() };
    let (end, mut last) = (Instant::now() + Duration::from_secs(40), String::new());
    while let Ok(l) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
        if let Some(u) = find_url(&l) {
            tunnel.url = u;
            return Ok(tunnel);
        }
        if l.contains("ERR") || l.contains("error") { last = l; }
    }
    bail!("{} {last}", t("Tünel açılamadı.", "The tunnel could not be opened."))
}

#[cfg(test)]
mod tests {
    use super::find_url;

    #[test]
    fn urls_are_found_in_tool_output() {
        assert_eq!(find_url("INF |  https://tall-red-fox.trycloudflare.com  |").as_deref(), Some("https://tall-red-fox.trycloudflare.com"));
        assert_eq!(find_url("msg=\"started tunnel\" url=https://ab12.ngrok-free.app").as_deref(), Some("https://ab12.ngrok-free.app"));
        assert_eq!(find_url("https://api.trycloudflare.com/tunnel failed"), None);
    }
}
