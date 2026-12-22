use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use nvim_rs::UiAttachOptions;
use nvim_rs::create::tokio::new_child_cmd;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::ChildStderr;
use tokio::sync::Notify;
use tokio::sync::mpsc::UnboundedReceiver;
use winit::event_loop::EventLoopProxy;

use super::handler::{NextServer, RedrawHandler, Writer};
use super::launch;
use super::{NvimCommand, coalesce};
use crate::app::UserEvent;
use crate::config::NvimLaunch;

pub async fn run(
    launch: NvimLaunch,
    multigrid: bool,
    lua: LuaFeatures,
    cols: u64,
    rows: u64,
    proxy: EventLoopProxy<UserEvent>,
    commands: UnboundedReceiver<NvimCommand>,
) {
    let result = session(&launch, multigrid, lua, cols, rows, proxy.clone(), commands).await;
    let result = match result {
        Ok(reason) => Ok(reason),
        Err(err) => {
            tokio::time::sleep(Duration::from_millis(150)).await;
            let tail = STDERR_TAIL.lock().unwrap().join("\n");
            Err(if tail.is_empty() {
                format!("{err:#}")
            } else {
                format!("{tail}\n\n{err:#}")
            })
        }
    };
    let _ = proxy.send_event(UserEvent::NvimExited(result));
}

async fn session(
    launch: &NvimLaunch,
    multigrid: bool,
    lua: LuaFeatures,
    cols: u64,
    rows: u64,
    proxy: EventLoopProxy<UserEvent>,
    mut commands: UnboundedReceiver<NvimCommand>,
) -> Result<String> {
    let started = Instant::now();
    let mut cmd = launch::command(launch);
    let mut size = (cols, rows);
    let mut restarted = false;
    let mut reattached = false;
    let mut left_behind = Vec::new();
    loop {
        log::info!("starting: {:?}", cmd.as_std());
        let next = Arc::new(Mutex::new(None));
        let moved = Arc::new(Notify::new());
        let handler = RedrawHandler::new(proxy.clone(), started, next.clone(), moved.clone());
        let (nvim, mut io, mut child) = new_child_cmd(&mut cmd, handler)
            .await
            .with_context(|| {
                let program = cmd.as_std().get_program();
                if launch.no_wsl {
                    format!("cannot start {program:?}, is Neovim installed and on the PATH? (`nvim` in config.toml takes a full path)")
                } else {
                    format!("cannot start {program:?}")
                }
            })?;
        launch::bind_to_parent(&child);
        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(forward_stderr(stderr));
        }

        let mut opts = UiAttachOptions::new();
        opts.set_rgb(true).set_linegrid_external(true);
        if reattached && multigrid {
            let _ = nvim.ui_attach(size.0 as i64, size.1 as i64, &opts).await;
            let _ = nvim.ui_detach().await;
        }
        opts.set_multigrid_external(multigrid);
        nvim.ui_attach(size.0 as i64, size.1 as i64, &opts)
            .await
            .context("nvim_ui_attach failed")?;
        log::info!("ui_attach done after {:?}", started.elapsed());
        tokio::spawn(install_lua(nvim.clone(), lua));
        if restarted && let Err(err) = nvim.exec_lua(EXIT_WITH_GUI, vec![]).await {
            log::warn!(":restart: cannot tie the server to the window: {err}");
        }

        if reattached && multigrid {
            let resend = "silent! noautocmd -tab split | noautocmd tabclose";
            if let Err(err) = nvim.command(resend).await {
                log::debug!(":connect: {err}");
            }
        }

        let io_result = {
            let commands_done = command_loop(nvim.clone(), &mut commands, &mut size);
            let hung_up = ssh_restart(launch, &next);
            tokio::pin!(commands_done, hung_up);
            tokio::select! {
                result = &mut io => Some(result),
                () = &mut commands_done => Some((&mut io).await),
                () = &mut hung_up => None,
                () = moved.notified() => None,
            }
        };
        drop(nvim);
        let next = next.lock().unwrap().take();
        let connect = matches!(next, Some(NextServer::Other(_)));
        match io_result {
            Some(Ok(Ok(()))) => {}
            Some(Ok(Err(err))) if err.is_channel_closed() => {}
            Some(Ok(Err(err))) => log::warn!("RPC loop ended with an error: {err}"),
            Some(Err(err)) => log::warn!("RPC task aborted: {err}"),
            None => {
                io.abort();
                if !connect {
                    let _ = child.start_kill();
                }
            }
        }
        let addr = match next {
            Some(NextServer::Other(addr)) => {
                left_behind.push(child);
                addr
            }
            Some(NextServer::Restarted(addr)) => {
                child.wait().await.context("waiting for the nvim process")?;
                addr
            }
            None => {
                let status = child.wait().await.context("waiting for the nvim process")?;
                return Ok(format!("nvim exited ({status})"));
            }
        };
        cmd = launch::bridge_command(launch, &addr).context("cannot write the bridge script")?;
        restarted = !connect;
        reattached = connect;
        let _ = proxy.send_event(UserEvent::NvimRestarted);
    }
}

async fn ssh_restart(launch: &NvimLaunch, next: &Mutex<Option<NextServer>>) {
    if launch.ssh.is_none() {
        return std::future::pending().await;
    }
    while !matches!(*next.lock().unwrap(), Some(NextServer::Restarted(_))) {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
}

const EXIT_WITH_GUI: &str = r#"
vim.api.nvim_create_autocmd('UILeave', {
  desc = 'nvright: exit with the GUI',
  callback = function()
    if #vim.api.nvim_list_uis() > 0 or vim.v.exiting ~= vim.NIL then
      return
    end
    vim.schedule(function()
      if #vim.fn.getbufinfo({ bufmodified = 1 }) == 0 then
        vim.cmd('qall!')
      else
        vim.uv.kill(vim.uv.os_getpid(), 'sigterm')
      end
    end)
  end,
})
"#;

const WHEEL: &str = r#"
local chan = ...
local busy = false
local again = _G.nvright_mousescroll
local function sync()
  if busy then
    return
  end
  local s = again or vim.o.mousescroll
  again = nil
  _G.nvright_mousescroll = s
  local ver = tonumber(s:match('ver:(%d+)')) or 3
  local hor = tonumber(s:match('hor:(%d+)')) or 6
  pcall(vim.rpcnotify, chan, 'nvright_wheel', ver, hor)
  busy = true
  vim.o.mousescroll = 'ver:1,hor:1'
  busy = false
end
vim.api.nvim_create_autocmd('OptionSet', {
  group = vim.api.nvim_create_augroup('nvright_wheel', {}),
  pattern = 'mousescroll',
  desc = 'nvright: wheel multiplier',
  callback = sync,
})
sync()
"#;

async fn install_lua(nvim: nvim_rs::Neovim<Writer>, lua: LuaFeatures) {
    let id = match nvim.get_chan_info(0).await {
        Ok(info) => info
            .iter()
            .find(|(k, _)| k.as_str() == Some("id"))
            .and_then(|(_, v)| v.as_i64())
            .unwrap_or(0),
        Err(err) => {
            log::warn!("no channel id, nvim-side Lua not installed: {err}");
            return;
        }
    };
    if let Err(err) = nvim.exec_lua(WHEEL, vec![id.into()]).await {
        log::warn!("wheel setup not installed in nvim: {err}");
    }
    if let Err(err) = nvim.exec_lua(crate::preview::LUA, vec![id.into()]).await {
        log::warn!("markdown preview not installed in nvim: {err}");
    }
    if lua.multicursor && let Err(err) = nvim.exec_lua(MCURSOR, vec![id.into()]).await {
        log::warn!("multicursor drawing not set up: {err}");
    }
    if let Err(err) = nvim.exec_lua(crate::scrollbar::LUA, vec![id.into()]).await {
        log::warn!("scrollbar marks not set up in nvim: {err}");
    }
    let distros: Vec<rmpv::Value> = crate::distros::targets()
        .into_iter()
        .map(rmpv::Value::from)
        .collect();
    if let Err(err) = nvim.set_var("nvright_distros", rmpv::Value::Array(distros)).await {
        log::debug!("g:nvright_distros: {err}");
    }
    if let Err(err) = nvim.exec_lua(crate::distros::LUA, vec![id.into()]).await {
        log::warn!(":NvrightNew not installed: {err}");
    }
    if let Err(err) = nvim.exec_lua(crate::settings::LUA, vec![id.into()]).await {
        log::warn!(":Nvright not installed: {err}");
    }
    if lua.recent && let Err(err) = nvim.exec_lua(crate::jumplist::LUA, vec![id.into()]).await {
        log::warn!("recent files not tracked: {err}");
    }
    if let Err(err) = nvim.exec_lua(SHOT, vec![id.into()]).await {
        log::warn!(":NvrightShot not installed: {err}");
    }
    if let Err(err) = nvim.exec_lua(crate::kitty::LUA, vec![id.into()]).await {
        log::warn!("kitty graphics not set up in nvim: {err}");
    }
    if lua.ui_img && let Err(err) = nvim.exec_lua(crate::ui_img::LUA, vec![id.into()]).await {
        log::warn!("vim.ui.img backend not installed: {err}");
    }
    if let Some(path) = crate::icons::remote() {
        let found = nvim
            .exec_lua(
                "return { vim.env.WSL_DISTRO_NAME or '', vim.fn.expand((...)) }",
                vec![path.into()],
            )
            .await;
        let found = found.ok().and_then(|v| {
            let v = v.as_array()?;
            Some((v.first()?.as_str()?.to_string(), v.get(1)?.as_str()?.to_string()))
        });
        if let Some((distro, path)) = found {
            let path = crate::settings::windows_path(&distro, &path);
            let _ = tokio::task::spawn_blocking(move || crate::icons::open(&path)).await;
        }
    }
    if let Some(code) = crate::icons::lua()
        && let Err(err) = nvim.exec_lua(code, vec![]).await
    {
        log::warn!("icons script failed: {err}");
    }
    if let Some(msg) = crate::icons::failure() {
        let _ = nvim
            .exec_lua("vim.notify((...), vim.log.levels.WARN)", vec![msg.into()])
            .await;
    }
    let ignored = std::mem::take(&mut *crate::config::IGNORED.lock().unwrap());
    if !ignored.is_empty() {
        let more = match ignored.len() {
            0..=2 => String::new(),
            n => format!(" and {} more", n - 2),
        };
        let shown = ignored.iter().take(2).cloned().collect::<Vec<_>>().join(", ");
        let msg = format!("nvright: ignored in config.toml: {shown}{more}");
        let _ = nvim
            .exec_lua("vim.notify((...), vim.log.levels.WARN)", vec![msg.into()])
            .await;
    }
}

async fn command_loop(
    nvim: nvim_rs::Neovim<Writer>,
    commands: &mut UnboundedReceiver<NvimCommand>,
    size: &mut (u64, u64),
) {
    let mut pending = Vec::new();
    while let Some(first) = commands.recv().await {
        pending.push(first);
        while let Ok(next) = commands.try_recv() {
            pending.push(next);
        }
        for cmd in coalesce(pending.drain(..)) {
            if let NvimCommand::Resize { cols, rows } = cmd {
                *size = (cols, rows);
            }
            execute(&nvim, cmd).await;
        }
    }
}

const SLOW_RESPONSE: Duration = Duration::from_millis(50);

async fn execute(nvim: &nvim_rs::Neovim<Writer>, cmd: NvimCommand) {
    let started = Instant::now();
    let what = match &cmd {
        NvimCommand::Input(keys) => format!("nvim_input {keys:?}"),
        NvimCommand::Mouse { button, action, .. } => format!("nvim_input_mouse {button} {action}"),
        NvimCommand::Resize { cols, rows } => format!("ui_try_resize {cols}x{rows}"),
        NvimCommand::Focus(gained) => format!("ui_set_focus {gained}"),
        NvimCommand::Paste(text) => format!("nvim_paste {} bytes", text.len()),
        NvimCommand::Quit => "confirm qa".to_string(),
        NvimCommand::Lua(code, args) => format!("exec_lua {code:?} {args:?}"),
    };
    let nvim = nvim.clone();
    let mut request = Box::pin(async move {
        let result = match cmd {
            NvimCommand::Input(keys) => nvim.input(&keys).await.map(drop),
            NvimCommand::Mouse {
                button,
                action,
                modifier,
                grid,
                row,
                col,
            } => {
                nvim.input_mouse(
                    button,
                    action,
                    &modifier,
                    grid as i64,
                    row as i64,
                    col as i64,
                )
                .await
            }
            NvimCommand::Resize { cols, rows } => nvim.ui_try_resize(cols as i64, rows as i64).await,
            NvimCommand::Focus(gained) => nvim.ui_set_focus(gained).await,
            NvimCommand::Paste(text) => nvim.paste(&text, true, -1).await.map(drop),
            NvimCommand::Lua(code, args) => nvim.exec_lua(&code, args).await.map(drop),
            NvimCommand::Quit => nvim.command("confirm qa").await,
        };
        let elapsed = started.elapsed();
        if elapsed > SLOW_RESPONSE {
            log::warn!(
                "slow nvim reply to {what}: {} ms",
                elapsed.as_millis()
            );
        }
        match result {
            Err(err) if what == "confirm qa" => log::debug!("{what}: {err}"),
            Err(err) => log::warn!("nvim request failed ({what}): {err}"),
            Ok(()) => {}
        }
    });
    if tokio::time::timeout(SLOW_RESPONSE, &mut request).await.is_err() {
        // log::debug!("not waiting for nvim any longer");
        tokio::spawn(request);
    }
}

static STDERR_TAIL: Mutex<Vec<String>> = Mutex::new(Vec::new());

#[derive(Debug, Clone, Copy)]
pub struct LuaFeatures {
    pub ui_img: bool,
    pub multicursor: bool,
    pub recent: bool,
}

const MCURSOR: &str = include_str!("../mcursor.lua");
const SHOT: &str = include_str!("../shot.lua");

async fn forward_stderr(stderr: ChildStderr) {
    let mut lines = BufReader::new(stderr).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        log::warn!("nvim stderr: {line}");
        let mut tail = STDERR_TAIL.lock().unwrap();
        if tail.len() == 5 {
            tail.remove(0);
        }
        tail.push(line);
    }
}
