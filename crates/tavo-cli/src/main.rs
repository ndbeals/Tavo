//! `tavo`: command-line client for the daemon.

mod cli;
mod render;

use std::process::ExitCode;
use std::time::Duration;

use jsonrpsee::core::ClientError;
use tavo_core::config::{Edit, LinkWhen, ProfileId};
use tavo_core::{DeviceId, LIGHTING_FULL, Lighting, Mode};
use tavo_ipc::lifecycle::{
    StartOptions, StopOutcome, connect_or_start, ensure_compatible, stop_daemon,
};
use tavo_ipc::{
    Client, ConnectError, DevicesReply, Event, Instance, TavoApiClient, Topic, connect,
};
use std::io::IsTerminal;

use crate::cli::{Cli, Commands, ConfigCommand, DaemonCommand, DebugCommand, ProfileCommand};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const DEFAULT_SPY_SECONDS: u64 = 15;
/// How long to keep asking after the daemon reports no devices: a freshly started daemon
/// (or a just-woken mouse) needs a few seconds to probe the receiver. The first scan took about 4 s on a G502.
const RESCAN_WAIT: Duration = Duration::from_secs(10);
const RESCAN_POLL: Duration = Duration::from_millis(500);

fn main() -> ExitCode {
    let cli = Cli::parse();
    // One current-thread runtime for every command; IPC needs its I/O and timer drivers.
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(run(cli)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

/// Turns an RPC failure into a message a person can act on.
fn rpc<T>(r: std::result::Result<T, ClientError>) -> Result<T> {
    r.map_err(|e| match e {
        ClientError::Call(obj) => render::friendly_error(obj.code(), obj.message()).into(),
        other => other.to_string().into(),
    })
}

async fn run(cli: Cli) -> Result<()> {
    let instance = Instance::from_env()?;
    let command = match cli.command {
        Commands::Daemon(d) => return daemon(&instance, d.command).await,
        command => command,
    };
    let client = connect_or_start(&instance, &StartOptions::default()).await?;
    ensure_compatible(&client).await?;
    // Profile and config commands work without a mouse.
    let command = match command {
        Commands::Profile(p) => return profile(&client, p.command).await,
        Commands::Config(c) => return config(&client, c.command).await,
        command => command,
    };
    let devices = devices_list(&client).await?;
    if let Commands::Devices = command {
        print!("{}", render::render_devices(&devices));
        return Ok(());
    }
    let id = render::pick_device(&devices, cli.device.as_deref())?;
    match command {
        Commands::Dpi(a) => match a.value {
            Some(v) => println!("DPI: {}", rpc(client.device_set_dpi(id, v).await)?),
            None => println!("DPI: {}", rpc(client.device_dpi(id).await)?),
        },
        Commands::Rate(a) => match a.hz {
            Some(hz) => {
                println!(
                    "report rate: {} Hz",
                    rpc(client.device_set_report_rate(id, hz).await)?
                );
            }
            None => println!(
                "report rate: {} Hz",
                rpc(client.device_report_rate(id).await)?
            ),
        },
        Commands::Mode(a) => match a.mode.as_deref() {
            None => println!("mode: {}", mode_name(&rpc(client.device_mode(id).await)?)),
            Some(m) => {
                let mode = match m {
                    "onboard" => Mode::Onboard,
                    "host" => Mode::Host,
                    other => {
                        return Err(format!("mode must be onboard or host, not {other:?}").into());
                    }
                };
                rpc(client.device_set_mode(id, mode.clone()).await)?;
                println!("mode: {}", mode_name(&mode));
            }
        },
        Commands::Led(a) => led(&client, id, &a.args).await?,
        Commands::Battery => print!(
            "{}",
            render::render_battery(&rpc(client.device_battery(id).await)?)
        ),
        Commands::Onboard(a) => {
            let reply = rpc(client.device_onboard_profile(id, a.sector).await)?;
            print!(
                "{}{}",
                render::render_directory(&reply.directory),
                render::render_profile(&reply.profile)
            );
        }
        Commands::Spy(a) => spy(&client, id, a.seconds.unwrap_or(DEFAULT_SPY_SECONDS)).await?,
        Commands::Debug(d) => match d.command {
            DebugCommand::MacroWrite(a) => {
                rpc(client
                    .debug_macro_write(id, a.sector, render::parse_hex(&a.hex)?)
                    .await)?;
                println!("wrote sector {}", a.sector);
            }
            DebugCommand::Bind(a) => {
                let binding: [u8; 4] = render::parse_hex(&a.hex)?
                    .try_into()
                    .map_err(|_| "binding must be exactly 4 bytes (8 hex digits)")?;
                let backup = rpc(client.debug_bind(id, a.button, binding).await)?;
                println!("rebound G{}; backup written to {backup}", a.button);
            }
        },
        Commands::Devices | Commands::Daemon(_) | Commands::Profile(_) | Commands::Config(_) => {
            unreachable!("handled above")
        }
    }
    Ok(())
}

fn profile_id(s: &str) -> Result<ProfileId> {
    Ok(ProfileId::new(s)?)
}

fn app_link(path: &str) -> Result<String> {
    Ok(render::app_link(path, |p| {
        std::path::Path::new(p).is_dir()
    })?)
}

async fn profile(client: &Client, cmd: ProfileCommand) -> Result<()> {
    match cmd {
        ProfileCommand::List(a) => {
            let reply = rpc(client.profiles_list().await)?;
            print!(
                "{}",
                render::render_profile_tree(&reply, a.filter.as_deref())
            );
        }
        ProfileCommand::Show(a) => {
            let reply = rpc(client.profile_get(profile_id(&a.id)?).await)?;
            print!(
                "{}",
                render::render_resolved(&reply, std::io::stdout().is_terminal())
            );
        }
        ProfileCommand::Use(a) => {
            let active = rpc(client.profile_use(profile_id(&a.id)?).await)?;
            println!("{}", render::render_active(&active));
        }
        ProfileCommand::Pin(a) => {
            let profile = Some(profile_id(&a.id)?);
            rpc(client.config_edit(Edit::Pin { profile }).await)?;
            println!("pinned {}", a.id);
        }
        ProfileCommand::Unpin => {
            rpc(client.config_edit(Edit::Pin { profile: None }).await)?;
            println!("unpinned");
        }
        ProfileCommand::Link(a) => {
            let app = app_link(&a.path)?;
            let when = match a.running {
                true => LinkWhen::Running,
                false => LinkWhen::Focus,
            };
            let edit = Edit::LinkApp {
                profile: profile_id(&a.id)?,
                app: app.clone(),
                when,
            };
            rpc(client.config_edit(edit).await)?;
            println!("linked {app} to {}", a.id);
        }
        ProfileCommand::Unlink(a) => {
            let profile = profile_id(&a.id)?;
            // a path the normalizing refuses still gets tried as given, but its error is the one shown
            let mut error = app_link(&a.path).err();
            let is_dir = |p: &str| std::path::Path::new(p).is_dir();
            for app in render::unlink_candidates(&a.path, is_dir) {
                let edit = Edit::UnlinkApp {
                    profile: profile.clone(),
                    app: app.clone(),
                };
                match rpc(client.config_edit(edit).await) {
                    Ok(()) => {
                        println!("unlinked {app} from {}", a.id);
                        return Ok(());
                    }
                    Err(e) => {
                        error.get_or_insert(e);
                    }
                }
            }
            return Err(error.expect("unlink_candidates is never empty"));
        }
        ProfileCommand::New(a) => {
            let edit = Edit::CreateProfile {
                id: profile_id(&a.id)?,
                name: a.name,
                parent: a.parent.as_deref().map(profile_id).transpose()?,
            };
            rpc(client.config_edit(edit).await)?;
            println!("created {}", a.id);
        }
        ProfileCommand::Save(a) => {
            let reply = rpc(client.profile_save(profile_id(&a.id)?).await)?;
            print!("{}", render::render_save(&reply));
        }
    }
    Ok(())
}

async fn config(client: &Client, cmd: ConfigCommand) -> Result<()> {
    match cmd {
        ConfigCommand::Check => {
            let status = rpc(client.config_problems().await)?;
            let text = render::render_problems(&status);
            print!("{text}");
            if render::has_errors(&status) {
                return Err("the config has errors".into());
            }
            if text.is_empty() {
                println!("config ok");
            }
        }
        ConfigCommand::Undo => match rpc(client.config_undo().await)? {
            Some(what) => println!("undid: {what}"),
            None => println!("nothing to undo"),
        },
        ConfigCommand::Redo => match rpc(client.config_redo().await)? {
            Some(what) => println!("redid: {what}"),
            None => println!("nothing to redo"),
        },
    }
    Ok(())
}

fn mode_name(m: &Mode) -> &'static str {
    match m {
        Mode::Onboard => "onboard",
        Mode::Host => "host",
    }
}

/// The daemon's device list. An empty list makes the daemon rescan, so it keeps asking for a while
/// for a mouse that was asleep or a daemon that is still on its first scan.
async fn devices_list(client: &Client) -> Result<DevicesReply> {
    let deadline = tokio::time::Instant::now() + RESCAN_WAIT;
    loop {
        let reply = rpc(client.devices_list().await)?;
        if reply.devices.iter().any(render::is_mouse)
            || reply.ghub_running
            || tokio::time::Instant::now() >= deadline
        {
            return Ok(reply);
        }
        tokio::time::sleep(RESCAN_POLL).await;
    }
}

async fn led(client: &Client, id: DeviceId, args: &[String]) -> Result<()> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let parse_lighting = |s: &str| -> Result<Lighting> {
        if s == "off" {
            Ok(Lighting::Off)
        } else {
            Ok(Lighting::Fixed {
                rgb: render::parse_color(s)?,
                brightness: LIGHTING_FULL,
            })
        }
    };
    match args.as_slice() {
        [] => {
            let devices = rpc(client.devices_list().await)?.devices;
            let caps = (devices.iter())
                .find(|d| d.info.id == id)
                .map(|d| &d.info.capabilities);
            for z in caps.into_iter().flat_map(|c| &c.lighting) {
                println!("zone {}: {:?}", z.index, z.location);
            }
        }
        ["off"] => {
            let devices = rpc(client.devices_list().await)?.devices;
            let zones: Vec<u8> = devices
                .iter()
                .filter(|d| d.info.id == id)
                .flat_map(|d| d.info.capabilities.lighting.iter().map(|z| z.index))
                .collect();
            for zone in zones {
                rpc(client
                    .device_set_lighting(id.clone(), zone, Lighting::Off)
                    .await)?;
            }
            println!("lighting off");
        }
        [zone, color] => {
            let zone: u8 = zone
                .parse()
                .map_err(|_| format!("zone {zone:?} is not a number"))?;
            rpc(client
                .device_set_lighting(id, zone, parse_lighting(color)?)
                .await)?;
            println!("zone {zone}: {color}");
        }
        _ => return Err("usage: tavo led [ZONE COLOR|off]".into()),
    }
    Ok(())
}

/// Prints the button events for `seconds`; the daemon reports buttons whenever it has the mouse.
async fn spy(client: &Client, id: DeviceId, seconds: u64) -> Result<()> {
    let mut sub = rpc(client.subscribe_events(vec![Topic::Buttons]).await)?;
    rpc(client.device_spy(id.clone(), true).await)?;
    println!(
        "Listening for {seconds} s (buttons are reported while a host-mode profile is active)..."
    );
    let deadline = tokio::time::sleep(Duration::from_secs(seconds));
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            () = &mut deadline => break,
            event = sub.next() => match event {
                Some(Ok(Event::Buttons { id: from, pressed })) if from == id => {
                    let names: Vec<String> = pressed.iter().map(|n| format!("G{n}")).collect();
                    println!("{}", if names.is_empty() { "(released)".to_owned() } else { names.join(" ") });
                }
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(e.into()),
                None => return Err("the daemon closed the connection".into()),
            },
        }
    }
    rpc(client.device_spy(id, false).await)?;
    Ok(())
}

async fn start(instance: &Instance) -> Result<()> {
    let client = connect_or_start(instance, &StartOptions::default()).await?;
    let i = rpc(client.daemon_info().await)?;
    println!("tavod running (pid {})", i.pid);
    if !i.elevated {
        print!("{}", render::NOT_ADMIN_HINT);
    }
    Ok(())
}

fn print_stopped(outcome: StopOutcome) {
    match outcome {
        StopOutcome::StoppedTrayOpen => {
            println!("tavod stopped; the tray icon hasn't closed yet")
        }
        _ => println!("tavod stopped"),
    }
}

async fn daemon(instance: &Instance, cmd: DaemonCommand) -> Result<()> {
    match cmd {
        DaemonCommand::Start => start(instance).await?,
        DaemonCommand::Stop => match stop_daemon(instance).await? {
            StopOutcome::NotRunning => println!("tavod is not running"),
            stopped => print_stopped(stopped),
        },
        DaemonCommand::Restart => {
            let stopped = stop_daemon(instance).await?;
            if stopped != StopOutcome::NotRunning {
                print_stopped(stopped);
            }
            start(instance).await?;
        }
        DaemonCommand::Autostart(a) => {
            let enabled = match a.state.as_str() {
                "on" => true,
                "off" => false,
                _ => return Err("usage: tavo daemon autostart on|off".into()),
            };
            println!("Windows will ask for permission once.");
            let exe = tavo_ipc::lifecycle::daemon_exe(&StartOptions::default());
            tavo_ipc::autostart::set_autostart(enabled, &exe)?;
            println!("autostart {}", if enabled { "on" } else { "off" });
        }
        DaemonCommand::Status => match connect(instance).await {
            Ok(client) => {
                print!(
                    "{}",
                    render::render_daemon_info(&rpc(client.daemon_info().await)?)
                );
            }
            Err(ConnectError::NotRunning) => println!("tavod is not running"),
            Err(e) => return Err(e.into()),
        },
    }
    Ok(())
}
