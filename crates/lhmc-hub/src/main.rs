#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;
use clap::Parser;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Fullscreen, Icon, Theme, WindowBuilder};
use wry::{WebContext, WebViewBuilder};

enum HubEvent {
    ToggleFullscreen,
}

const EMBEDDED_ICON_PNG: &[u8] = include_bytes!("../../../apps/lhmc_web/public/icon-192.png");
const DEFAULT_LAN_URL: &str = "http://127.0.0.1:8484";

#[derive(Debug, Parser)]
#[command(name = "lhmc-hub", about = "LHMC – Local Host Media Centre Desktop Hub")]
struct Args {
    /// Explicit LHMC server URL (e.g. http://192.168.1.100:8484)
    #[arg(long, env = "LHMC_SERVER_URL")]
    url: Option<String>,

    /// Start in 10-Foot TV / HTPC mode (?tv=1)
    #[arg(long)]
    tv: bool,

    /// Start in fullscreen mode
    #[arg(long)]
    fullscreen: bool,
}

fn load_window_icon() -> Option<Icon> {
    let img = image::load_from_memory(EMBEDDED_ICON_PNG).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    Icon::from_rgba(img.into_raw(), w, h).ok()
}

fn data_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            return PathBuf::from(local).join("LHMC-Hub");
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            return PathBuf::from(xdg).join("lhmc-hub");
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join(".local/share/lhmc-hub");
        }
    }
    PathBuf::from("./data/hub-profile")
}

fn probe_health(base_url: &str) -> bool {
    let client = match reqwest::blocking::Client::builder()
        .timeout(Duration::from_millis(650))
        .build()
    {
        Ok(c) => c,
        Err(_) => return false,
    };
    let health_url = format!("{}/api/v1/health", base_url.trim_end_matches('/'));
    client
        .get(health_url)
        .send()
        .map(|r| r.status().is_success())
        .unwrap_or(false)
}

fn build_launcher_html(initial_candidate: &str, tv_mode: bool) -> String {
    let suffix = if tv_mode { "/?tv=1" } else { "/" };
    let safe_default = initial_candidate
        .trim_end_matches('/')
        .replace(['"', '<'], "");
    format!(
        r#"<!doctype html>
<html lang="de">
<head>
<meta charset="UTF-8" />
<meta name="viewport" content="width=device-width,initial-scale=1" />
<title>LHMC Hub</title>
<style>
  * {{ box-sizing: border-box; margin: 0; padding: 0; }}
  html, body {{
    width: 100%; height: 100%;
    background: radial-gradient(ellipse 70% 45% at 50% 0%, rgba(229,9,20,0.16), transparent 70%), #050507;
    color: #f5f6fa; font-family: 'Segoe UI', system-ui, -apple-system, sans-serif;
    display: flex; align-items: center; justify-content: center;
  }}
  .card {{
    width: 560px; max-width: 92vw; padding: 38px 36px; border-radius: 18px;
    background: #0f121b; border: 1px solid rgba(255,255,255,0.12);
    box-shadow: 0 24px 64px rgba(0,0,0,0.75); text-align: center;
  }}
  h1 {{ font-size: 1.75rem; font-weight: 850; margin-bottom: 8px; }}
  .sub {{ font-size: 0.94rem; color: #a5adbe; margin-bottom: 18px; line-height: 1.5; }}
  .status {{ font-size: 0.92rem; color: #93c5fd; min-height: 24px; margin-bottom: 16px; }}
  .err {{ color: #fca5a5; }}
  .row {{ display: flex; gap: 10px; justify-content: center; flex-wrap: wrap; margin-top: 12px; }}
  input {{
    width: 100%; height: 42px; padding: 0 14px; border-radius: 10px;
    border: 1.5px solid rgba(255,255,255,0.22); background: #080a10; color: #fff;
    font-size: 0.96rem; text-align: center;
  }}
  button {{
    height: 42px; padding: 0 20px; border-radius: 10px; border: 1px solid rgba(255,255,255,0.18);
    background: #1b2030; color: #fff; font-size: 0.92rem; font-weight: 700; cursor: pointer;
  }}
  button.primary {{ background: #e50914; border-color: #e50914; }}
  button:hover {{ filter: brightness(1.12); }}
  .hint {{ margin-top: 20px; font-size: 0.78rem; color: #7b8499; }}
</style>
</head>
<body>
  <div class="card">
    <h1>LHMC Media Centre</h1>
    <div id="sub" class="sub">Suche lokalen LHMC-Server im Heimnetz...</div>
    <div id="st" class="status">Verbinde...</div>
    <input id="inp" type="text" value="{safe_default}" placeholder="http://192.168.1.100:8484" />
    <div class="row">
      <button id="go" class="primary">Verbinden</button>
      <button id="loc">Lokal (localhost:8484)</button>
    </div>
    <div class="hint">Tipp: Auf dem Server-PC zuerst <b>Start.bat</b> (Windows) bzw. <b>start-lhmc.sh</b> (Ubuntu) starten · F11 = Vollbild</div>
  </div>
<script>
(function() {{
  var KEY = 'lhmc_hub_server_url';
  var SUFFIX = '{suffix}';
  var inp = document.getElementById('inp');
  var st = document.getElementById('st');
  var sub = document.getElementById('sub');
  try {{
    var saved = localStorage.getItem(KEY);
    if (saved) inp.value = saved;
  }} catch (e) {{}}

  function norm(u) {{
    u = (u || '').trim().replace(/\/+$/, '');
    if (!u) return 'http://127.0.0.1:8484';
    if (!/^https?:\/\//i.test(u)) u = 'http://' + u;
    return u;
  }}

  async function tryUrl(u) {{
    var ctrl = new AbortController();
    var t = setTimeout(function() {{ ctrl.abort(); }}, 2000);
    try {{
      var r = await fetch(u + '/api/v1/health', {{ signal: ctrl.signal }});
      clearTimeout(t);
      return r.ok;
    }} catch (e) {{
      clearTimeout(t);
      return false;
    }}
  }}

  async function connectTo(raw) {{
    var u = norm(raw);
    inp.value = u;
    st.className = 'status';
    st.textContent = 'Prüfe ' + u + ' ...';
    if (await tryUrl(u)) {{
      try {{ localStorage.setItem(KEY, u); }} catch (e) {{}}
      st.textContent = 'Verbunden! Öffne LHMC...';
      window.location.replace(u + SUFFIX);
      return true;
    }}
    st.className = 'status err';
    st.textContent = 'Server unter ' + u + ' nicht erreichbar.';
    sub.textContent = 'Prüfe, ob der LHMC-Server läuft und Port 8484 in der Firewall offen ist.';
    return false;
  }}

  document.getElementById('go').onclick = function() {{ connectTo(inp.value); }};
  document.getElementById('loc').onclick = function() {{ connectTo('http://127.0.0.1:8484'); }};
  inp.onkeydown = function(e) {{ if (e.key === 'Enter') connectTo(inp.value); }};

  (async function autoProbe() {{
    var candidates = [norm(inp.value), 'http://127.0.0.1:8484', '{safe_default}'];
    var seen = {{}};
    for (var i = 0; i < candidates.length; i++) {{
      var c = candidates[i];
      if (seen[c]) continue;
      seen[c] = true;
      st.textContent = 'Prüfe ' + c + ' ...';
      if (await tryUrl(c)) {{
        try {{ localStorage.setItem(KEY, c); }} catch (e) {{}}
        window.location.replace(c + SUFFIX);
        return;
      }}
    }}
    st.className = 'status err';
    st.textContent = 'Kein laufender LHMC-Server gefunden — bitte Server starten oder IP eingeben.';
  }})();
}})();
</script>
</body>
</html>"#
    )
}

fn main() -> Result<()> {
    let args = Args::parse();
    let suffix = if args.tv { "/?tv=1" } else { "/" };

    // Fast native probe: if local server or configured URL is already up, open it directly with zero flash!
    let direct_target: Option<String> = if let Some(ref explicit) = args.url {
        let base = explicit.trim_end_matches('/');
        if probe_health(base) {
            Some(format!("{base}{suffix}"))
        } else {
            None
        }
    } else if probe_health("http://127.0.0.1:8484") {
        Some(format!("http://127.0.0.1:8484{suffix}"))
    } else if probe_health(DEFAULT_LAN_URL) {
        Some(format!("{DEFAULT_LAN_URL}{suffix}"))
    } else {
        None
    };

    let event_loop = EventLoopBuilder::<HubEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let mut win_builder = WindowBuilder::new()
        .with_title("LHMC – Local Host Media Centre")
        .with_inner_size(LogicalSize::new(1440.0, 900.0))
        .with_min_inner_size(LogicalSize::new(420.0, 600.0))
        .with_theme(Some(Theme::Dark));

    if let Some(icon) = load_window_icon() {
        win_builder = win_builder.with_window_icon(Some(icon));
    }
    if args.fullscreen {
        win_builder = win_builder.with_fullscreen(Some(Fullscreen::Borderless(None)));
    }

    let window = win_builder.build(&event_loop)?;

    let profile_dir = data_dir().join("webview");
    let _ = std::fs::create_dir_all(&profile_dir);
    let mut web_context = WebContext::new(Some(profile_dir));

    let mut wv_builder = WebViewBuilder::with_web_context(&mut web_context)
        .with_background_color((5, 5, 7, 255))
        .with_autoplay(true)
        .with_initialization_script(
            r#"
            window.addEventListener('keydown', function(e) {
              if (e.key === 'F11') {
                e.preventDefault();
                if (window.ipc) window.ipc.postMessage('toggle_fullscreen');
              }
            }, true);
            "#,
        )
        .with_ipc_handler(move |req| {
            if req.body() == "toggle_fullscreen" {
                let _ = proxy.send_event(HubEvent::ToggleFullscreen);
            }
        });

    if let Some(url) = direct_target {
        wv_builder = wv_builder.with_url(&url);
    } else {
        let initial = args.url.as_deref().unwrap_or(DEFAULT_LAN_URL);
        wv_builder = wv_builder.with_html(build_launcher_html(initial, args.tv));
    }

    #[cfg(target_os = "linux")]
    let _webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window.default_vbox().expect("GTK default vbox");
        wv_builder.build_gtk(vbox)?
    };
    #[cfg(not(target_os = "linux"))]
    let _webview = wv_builder.build(&window)?;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => *control_flow = ControlFlow::Exit,
            Event::UserEvent(HubEvent::ToggleFullscreen) => {
                if window.fullscreen().is_some() {
                    window.set_fullscreen(None);
                } else {
                    window.set_fullscreen(Some(Fullscreen::Borderless(None)));
                }
            }
            _ => {}
        }
    });
}
