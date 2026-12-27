//! Explicit local control or a headless MCP session. Never discover a window or read launcher consent.
use std::path::PathBuf;

use craft::automation::args::{EnvNames, FlagNames};
use craft::automation::security::client_token;
use deckcraft_engine::file_access::{self, AutomationRoots};
use deckcraft_mcp::{Backend, Headless, Remote, Server};

use crate::{CLI_COMMAND, automation_args::AutomationArgs, publication};

fn marked_profile(id: &str) -> Result<Option<PathBuf>, String> {
    let Some(path) = publication::platform(id).filter(|p| p.exists()) else { return Ok(None) };
    publication::select(&path, id, false).map_err(|cause| cause.reason().to_owned())?;
    Ok(Some(path))
}

fn headless_profile() -> Result<Option<PathBuf>, String> {
    if let Some(path) = std::env::var_os("AHA_LIMELIGHT_CONFIG_DIR") {
        return Ok((!path.to_str().is_some_and(|s| s.trim().is_empty())).then_some(path.into()));
    }
    marked_profile(if CLI_COMMAND == "aha-limelight-nightly-cli" { publication::NIGHTLY } else { publication::STABLE })
}

fn local_port(input: &str) -> Result<u16, String> {
    let port = match input.rsplit_once(':') {
        Some((host, port)) if host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost") => port,
        Some(_) => return Err("--connect requires Aha Limelight's IPv4 loopback address (127.0.0.1 or localhost).".into()),
        None => input,
    };
    port.parse::<u16>().ok().filter(|p| *p != 0).ok_or_else(|| "--connect needs a port number from 1 to 65535.".into())
}

pub(super) fn serve(args: &[String]) -> Result<(), String> {
    let mut roots = AutomationArgs::new(None, None);
    let (mut headless, mut sample, mut connect) = (false, false, None);
    let mut rest = args.iter().cloned();
    while let Some(arg) = rest.next() {
        if roots.consume(&arg, &mut rest)? { continue; }
        match arg.as_str() {
            "--headless" => headless = true,
            "--sample" => sample = true,
            "--connect" => connect = Some(local_port(&rest.next().ok_or("--connect needs a port or 127.0.0.1:PORT")?)?),
            flag if flag.starts_with("--connect=") => connect = Some(local_port(&flag["--connect=".len()..])?),
            other => return Err(format!("unknown mcp option `{other}`")),
        }
    }
    let backend: Box<dyn Backend> = if let Some(port) = connect {
        if headless || sample || !roots.read_roots.is_empty() || !roots.write_roots.is_empty() {
            return Err("--connect cannot be combined with headless options or automation roots.".into());
        }
        if CLI_COMMAND == "aha-limelight-nightly-cli" { return Err("The Nightly CLI cannot connect to the Stable control server.".into()); }
        let profile = marked_profile(publication::STABLE)?.ok_or("No Aha Limelight profile. Start Aha Limelight with --control PORT first.")?;
        let file = publication::control_key(&profile, port);
        let token = client_token(None, Some(&file), &FlagNames::default(), &EnvNames::for_app("AHA_LIMELIGHT")).map_err(|e| e.to_string())?;
        Box::new(Remote::connect(&format!("127.0.0.1:{port}"), &token).map_err(|e| format!("Aha Limelight control on port {port}: {e}"))?)
    } else {
        let roots = AutomationRoots::new(&roots.read_roots, &roots.write_roots)?;
        if let Some(dir) = headless_profile()? {
            deckcraft_engine::spell::set_user_dictionary_path(dir.join("Dictionaries").join("user.dic"));
        }
        let mut session = Headless::new();
        if sample { deckcraft_engine::sample::open_sample(&mut session.session).map_err(|e| e.to_string())?; }
        if let Some(roots) = roots {
            file_access::confine_process(roots.clone());
            let show = |paths: Vec<String>| if paths.is_empty() { "none".to_string() } else { paths.join(", ") };
            eprintln!(
                "{CLI_COMMAND}: files confined: read roots {}, write roots {}",
                show(roots.read_roots().map(|p| p.display().to_string()).collect()),
                show(roots.write_roots().map(|p| p.display().to_string()).collect())
            );
            session = session.with_automation_roots(Some(roots));
        }
        Box::new(session)
    };
    Server::new(backend).serve(std::io::stdin().lock(), std::io::stdout()).map_err(|e| e.to_string())
}
