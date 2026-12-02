#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod diagnostics;
mod downloads;
mod keychain;
use base64::Engine;
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

struct Runtime {
    child: Mutex<Child>,
    exit: Mutex<mpsc::Receiver<()>>,
    stopping: AtomicBool,
}

impl Runtime {
    fn stop(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        if let Ok(mut child) = self.child.lock() {
            // Closing the ownership pipe asks Node to cancel sessions and close its server.
            drop(child.stdin.take());
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn wait_for_exit(&self) -> bool {
        self.exit
            .lock()
            .map(|exit| exit.recv().is_ok())
            .unwrap_or(false)
            && !self.stopping.load(Ordering::SeqCst)
    }

    fn kill(&self) {
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
fn resolve_env(nomo_key: &str, void_key: &str) -> Option<String> {
    match std::env::var(nomo_key) {
        Ok(val) => Some(val),
        Err(_) => std::env::var(void_key).ok(),
    }
}

#[derive(serde::Deserialize)]
struct Ready {
    port: u16,
}

fn forward_runtime_stdout(
    stdout: impl BufRead,
    sender: mpsc::Sender<Result<String, String>>,
    exit_sender: mpsc::Sender<()>,
) {
    let mut lines = stdout.lines();
    let ready = lines
        .next()
        .ok_or("Runtime exited before readiness".to_owned())
        .and_then(|line| line.map_err(|error| error.to_string()));
    let _ = sender.send(ready);
    for _ in lines {}
    let _ = exit_sender.send(());
}

fn launch_runtime(
    resources: PathBuf,
    data: PathBuf,
    smoke: bool,
) -> Result<(Runtime, u16), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(&data)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700))?;
    }
    let workspace_key = if smoke {
        keychain::ephemeral()?
    } else {
        #[cfg(target_os = "macos")]
        {
            keychain::load_or_create(
                &data,
                &keychain::MacKeychain {
                    account: data.to_string_lossy().into_owned(),
                },
            )?
        }
        #[cfg(windows)]
        {
            keychain::load_or_create(
                &data,
                &keychain::WindowsCredentials {
                    account: data.to_string_lossy().into_owned(),
                },
            )?
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            return Err("Native workspace key storage is supported on macOS and Windows".into());
        }
    };
    let node = resources
        .join("bin")
        .join(if cfg!(windows) { "node.exe" } else { "node" });
    let mut search_path = vec![resources.join("bin")];
    search_path.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    let mut command = Command::new(node);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW for the owned Node runtime.
    }
    let mut child = command
        .arg(resources.join("runtime/runtime.mjs"))
        .current_dir(&data)
        .env("NOMO_DATA_DIR", &data)
        .env(
            "NOMO_WORKSPACE_KEY",
            base64::engine::general_purpose::STANDARD.encode(&workspace_key.bytes),
        )
        .env("PATH", std::env::join_paths(search_path)?)
        .env("NOMO_DESKTOP_WEB_ROOT", resources.join("web"))
        // The desktop webview is the operator's own window on the same
        // machine, i.e. the "local surface" of packages/workbench/src/gui.ts:
        // absent NOMO_PERMISSION_MODE it would default to the HTTP server's
        // locked "read-only" posture and hide writable tools from the smoke.
        .env("NOMO_PERMISSION_MODE", "normal")
        .env_remove("NODE_OPTIONS")
        .env_remove("NODE_PATH")
        .env_remove("NOMO_CONTROL_TOKEN")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let stdout = child.stdout.take().ok_or("Runtime stdout missing")?;
    let (sender, receiver) = mpsc::channel();
    let (exit_sender, exit_receiver) = mpsc::channel();
    std::thread::spawn(move || {
        forward_runtime_stdout(BufReader::new(stdout), sender, exit_sender);
    });
    let runtime = Runtime {
        child: Mutex::new(child),
        exit: Mutex::new(exit_receiver),
        stopping: AtomicBool::new(false),
    };
    let line = receiver.recv_timeout(Duration::from_secs(30))??;
    let ready: Ready = serde_json::from_str(&line)?;
    if ready.port == 0 {
        return Err("Runtime returned an invalid port".into());
    }
    workspace_key.finish_migration()?;
    Ok((runtime, ready.port))
}

fn main() {
    let mobile_smoke = std::env::args().any(|argument| argument == "--smoke-mobile");
    let desktop_smoke = std::env::args().any(|argument| argument == "--smoke-test");
    let runtime_exit_smoke = std::env::args().any(|argument| argument == "--smoke-runtime-exit");
    let smoke = mobile_smoke || desktop_smoke || runtime_exit_smoke;
    let visible_smoke = mobile_smoke || desktop_smoke;
    let smoke_data =
        std::env::temp_dir().join(format!("nomo-desktop-native-smoke-{}", std::process::id()));
    let cleanup_data = smoke_data.clone();
    let runtime_exited = Arc::new(AtomicBool::new(false));
    let setup_runtime_exited = runtime_exited.clone();
    // Tauri turns a failing setup hook into a build error and hands back no
    // error value, so the classified category is carried out of the hook here
    // rather than read back out of the log file.
    let startup_code = Arc::new(Mutex::new(None::<&'static str>));
    let setup_startup_code = startup_code.clone();
    // Diagnoses the webview half of a failing smoke: where the page-load
    // event actually lands relative to the fixed watchdog and eval windows.
    let page_start = Instant::now();
    let builder = tauri::Builder::default();
    let builder = if smoke {
        builder
    } else {
        builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
    };
    let app = match builder
        .setup(move |app| {
            let data = if smoke {
                smoke_data.clone()
            } else {
                app.path().app_data_dir()?
            };
            let result = (|| -> Result<(), Box<dyn std::error::Error>> {
                diagnostics::clear_startup(&data)?;
                let resources = if cfg!(debug_assertions) {
                    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources")
                } else {
                    app.path().resource_dir()?.join("resources")
                };
                let (runtime, port) = launch_runtime(resources, data.clone(), smoke)?;
                app.manage(runtime);
                let origin = format!("http://127.0.0.1:{port}");
            if smoke {
                let mut socket = std::net::TcpStream::connect(("127.0.0.1", port))?;
                socket.set_read_timeout(Some(Duration::from_secs(10)))?;
                write!(
                    socket,
                    "GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
                )?;
                let mut response = String::new();
                socket.take(1_048_576).read_to_string(&mut response)?;
                if !response.starts_with("HTTP/1.1 200") || !response.contains("NOMO") {
                    return Err("Packaged desktop runtime did not serve the workbench".into());
                }
                // A worker thread cannot read page state back without a tauri
                // invoke bridge: the title accessor reports the title set at
                // window creation, never the document title the page changes,
                // so a stalled probe is invisible to the host process. The
                // download event and this watchdog are the smoke's only
                // observable web outcomes.
                let timeout_app = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(20));
                    eprintln!("NOMO native desktop smoke timed out waiting for the webview download.");
                    eprintln!(
                        "NOMO native desktop smoke watchdog fired at {:?}.",
                        page_start.elapsed()
                    );
                    // AppHandle::exit terminates the process inside the run
                    // loop on macOS with 0 no matter which code was passed,
                    // so a failing smoke must leave through a direct exit
                    // after the sidecar is stopped, never through the
                    // requested shutdown.
                    timeout_app.state::<Runtime>().stop();
                    std::process::exit(1);
                });
            }
            let allowed = origin.clone();
            let download_origin = origin.clone();
            let download_root = if smoke { data.clone() } else { app.path().download_dir()? };
            std::fs::create_dir_all(&download_root)?;
            let smoke_file = data.join("nomo-desktop-download-smoke.txt");
            let finish_file = smoke_file.clone();
            let download_app = app.handle().clone();
            WebviewWindowBuilder::new(
                app,
                "main",
                WebviewUrl::External(format!("{origin}/").parse()?),
            )
            .title("NOMO")
            .visible(!smoke || visible_smoke)
            .inner_size(if mobile_smoke { 390.0 } else { 1200.0 }, if mobile_smoke { 844.0 } else { 820.0 })
            .min_inner_size(360.0, 520.0)
            .on_navigation(move |url| {
                if smoke { eprintln!("NOMO native desktop smoke navigation to {}.", url); }
                url.origin().ascii_serialization() == allowed
            })
            .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
            .on_download(move |_, event| {
                match event {
                    tauri::webview::DownloadEvent::Requested { url, destination } => {
                        eprintln!("NOMO native desktop smoke download requested for {}.", url);
                        if !downloads::allowed(&url, &download_origin) { return false; }
                        if smoke { *destination = smoke_file.clone(); }
                        // Wry picks a collision-free filename in Downloads. Keep it
                        // confined there rather than accepting arbitrary paths.
                        destination.parent() == Some(download_root.as_path())
                    }
                    tauri::webview::DownloadEvent::Finished { success, .. } => {
                        if smoke {
                            let downloaded = std::fs::read(&finish_file).ok();
                            let correct = success
                                && downloaded.as_deref() == Some(b"NOMO desktop download smoke");
                            if correct {
                                println!("NOMO native desktop smoke passed: bundled runtime, rendered WebView and Blob download verified. Mobile toolbar checks: {}.", mobile_smoke);
                            } else {
                                let reason = if !success {
                                    "WebView reported download failure"
                                } else if downloaded.is_none() {
                                    "download target missing"
                                } else {
                                    "download contents differ"
                                };
                                eprintln!("NOMO native desktop smoke failed: {reason}.");
                            }
                            // Same exit mechanism as the watchdog above.
                            download_app.state::<Runtime>().stop();
                            std::process::exit(if correct { 0 } else { 1 });
                        }
                        true
                    }
                    _ => false,
                }
            })
            .on_page_load(move |window, payload| {
                if smoke && !runtime_exit_smoke && matches!(payload.event(), tauri::webview::PageLoadEvent::Finished) {
                    eprintln!(
                        "NOMO native desktop smoke page loaded after {:?}.",
                        page_start.elapsed()
                    );
                    // Exercise the same browser Blob + anchor.download mechanism
                    // as the production document and conversation export buttons.
                    if mobile_smoke {
                        let _ = window.eval(r#"(() => {
                          const finish = text => { const a = document.createElement('a'); a.href = URL.createObjectURL(new Blob([text], {type: 'text/plain'})); a.download = 'nomo-desktop-download-smoke.txt'; document.body.appendChild(a); a.click(); a.remove(); };
                          const check = (ok, reason) => { if (!ok) throw Error(reason); };
                          let attempts = 0;
                          const timer = setInterval(() => {
                            const toggle = document.querySelector('.mobile-options-toggle');
                            if (!toggle) { if (++attempts > 150) { clearInterval(timer); finish('FAIL: React toolbar did not render'); } return; }
                            clearInterval(timer);
                            try {
                              check(innerWidth >= 360 && innerWidth <= 430, 'mobile viewport');
                              check(document.documentElement.scrollWidth <= innerWidth, 'horizontal overflow');
                              for (const button of document.querySelectorAll('.topbar > button')) {
                                const rect = button.getBoundingClientRect();
                                check(rect.width === 44 && rect.height === 44, 'toolbar target size');
                                check(button.querySelector('svg')?.getBoundingClientRect().width === 20, 'SVG size');
                              }
                              toggle.click();
                              setTimeout(() => {
                                try {
                                  check(document.querySelector('dialog[open]'), 'options dialog open');
                                   const actions = [...document.querySelectorAll('.mobile-action-list button')];
                                   check(actions.length >= 4, 'options present');
                                   check(actions.every(button => button.getBoundingClientRect().height >= 43.9), 'options touch size: ' + actions.map(button => button.getBoundingClientRect().height).join(','));
                                   const before = document.documentElement.dataset.theme;
                                   const themeButton = actions.find(button => /toggle theme|p\u0159epnout vzhled/i.test(button.getAttribute('aria-label') || ''));
                                   check(!!themeButton, 'theme action present');
                                   themeButton.click();
                                  setTimeout(() => {
                                    try { check(document.documentElement.dataset.theme !== before, 'theme action'); finish('NOMO desktop download smoke'); }
                                    catch (error) { finish('FAIL: ' + error.message); }
                                  }, 100);
                                } catch (error) { finish('FAIL: ' + error.message); }
                              }, 350);
                            } catch (error) { finish('FAIL: ' + error.message); }
                          }, 100);
                        })()"#);
                    } else if let Err(eval_error) = window.eval(r#"(() => {
                      const finish = text => { const a = document.createElement('a'); a.href = URL.createObjectURL(new Blob([text], {type: 'text/plain'})); a.download = 'nomo-desktop-download-smoke.txt'; document.body.appendChild(a); a.click(); a.remove(); };
                      let attempts = 0, opened = false;
                      const timer = setInterval(() => {
                        if (++attempts > 150) {
                          clearInterval(timer);
                          const selectors = ['#root', '.chat-container', '.composer', '.command-trigger', '.mobile-options-toggle', '.connection-gate', '.route-loading'];
                          const ui = {
                            viewport: [innerWidth, innerHeight],
                            selectors: Object.fromEntries(selectors.map(selector => [selector, !!document.querySelector(selector)]))
                          };
                          finish('FAIL: desktop UI probe ' + JSON.stringify(ui));
                          return;
                        }
                        const trigger = document.querySelector('.command-trigger');
                        if (!trigger) return;
                        if (!opened) { opened = true; trigger.click(); return; }
                        const options = [...document.querySelectorAll('.command-results [role=option]')];
                        const plan = options.find(option => option.querySelector('.command-copy strong')?.textContent?.trim() === '/plan');
                        if (!plan) return;
                        clearInterval(timer);
                        const palette = document.querySelector('.command-palette');
                        const composer = document.querySelector('.composer');
                        if (getComputedStyle(composer).overflow === 'hidden' || palette.getBoundingClientRect().height < 100) { finish('FAIL: command menu clipped'); return; }
                        plan.click();
                        setTimeout(() => {
                          const draft = document.querySelector('.composer textarea');
                          const prepared = draft?.value.startsWith('First propose a plan') || draft?.value.startsWith('Nejprve navrhni plán');
                          finish(prepared ? 'NOMO desktop download smoke' : 'FAIL: local plan command did not prepare its prompt');
                        }, 150);
                      }, 100);
                    })()"#) {
                        eprintln!("NOMO native desktop smoke eval failed: {}.", eval_error);
                    }
                }
            })
            .build()?;
                let monitor_app = app.handle().clone();
                let monitor_data = data.clone();
                let monitor_exited = setup_runtime_exited.clone();
                std::thread::spawn(move || {
                    if monitor_app.state::<Runtime>().wait_for_exit() {
                        monitor_exited.store(true, Ordering::SeqCst);
                        let _ = diagnostics::write_startup(&monitor_data, "RUNTIME_EXITED");
                        eprintln!("NOMO native desktop runtime exited unexpectedly.");
                        if runtime_exit_smoke {
                            let _ = std::fs::remove_dir_all(&monitor_data);
                            std::process::exit(1);
                        }
                        // The monitor thread only gets here when the runtime
                        // child has actually exited, so no stop is needed;
                        // a direct exit is the only one that reports 1 (the
                        // watchdog comment explains why).
                        std::process::exit(1);
                    }
                });
                if runtime_exit_smoke {
                    app.state::<Runtime>().kill();
                }
                Ok(())
            })();
            if let Err(error) = &result {
                let code = diagnostics::classify(error.as_ref());
                let _ = diagnostics::write_startup(&data, code);
                if let Ok(mut slot) = setup_startup_code.lock() {
                    *slot = Some(code);
                }
            }
            result
        })
        .build(tauri::generate_context!())
    {
        Ok(app) => app,
        Err(_) => {
            // Tauri reports a failing setup hook as a bare build error, so the
            // category captured inside the hook is the only thing that can
            // tell these two apart here.
            let guidance = startup_code
                .lock()
                .ok()
                .and_then(|slot| *slot)
                .and_then(|code| startup_guidance(code));
            match guidance {
                Some(guidance) => eprintln!("{guidance}"),
                None => eprintln!(
                    "NOMO could not start. Check desktop-startup.log in the application data directory; the log contains only a safe failure category."
                ),
            }
            std::process::exit(1);
        }
    };
    app.run(|app, event| {
        if let tauri::RunEvent::Exit = event {
            app.state::<Runtime>().stop();
        }
    });
    if smoke {
        let _ = std::fs::remove_dir_all(cleanup_data);
        eprintln!("NOMO native desktop smoke exited before download verification.");
        std::process::exit(1);
    }
}
/// Operator guidance per startup category. Fixed strings only: no error text,
/// no path and no environment value ever reaches the terminal from here.
fn startup_guidance(code: &str) -> Option<&'static str> {
    match code {
        "KEYCHAIN_ACCESS_DENIED" => Some(
            "NOMO could not read its workspace key.\n\
             \n\
             The key exists in your login keychain under the service\n\
             dev.void.desktop.workspace, but this build of the app is not on\n\
             that item's allowed list. There is no NOMO password and no\n\
             workspace password to enter.\n\
             \n\
             Fix it with either:\n\
             1. Keychain Access, search dev.void.desktop.workspace, open it,\n\
                Access Control tab, choose \"Allow all applications to access\n\
                this item\", save, then start NOMO again.\n\
             2. Build with a stable signing identity instead of an ad-hoc one,\n\
                so the allowed list survives every rebuild:\n\
             \x20  APPLE_SIGNING_IDENTITY=\"<your identity>\" pnpm --dir apps/desktop build\n\
             \n\
             Do not delete the keychain item: the existing encrypted workspace\n\
             cannot be read without its key.",
        ),
        "RUNTIME_STARTUP_FAILED" | "RUNTIME_NETWORK_FAILED" => Some(
            "NOMO could not start its bundled local runtime.\n\
             \n\
             This is the desktop runtime that serves the workbench on a local\n\
             loopback port, not a remote service. It either did not come up or\n\
             could not bind a loopback port.\n\
             \n\
             Check in order:\n\
             1. Rebuild so the runtime is prepared for this platform:\n\
             \x20  pnpm --dir apps/desktop prepare:runtime\n\
             2. Confirm nothing else needs the port, and that no firewall or\n\
                VPN client is intercepting loopback traffic.\n\
             3. Start NOMO again. No credentials are involved in this path.",
        ),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn runtime_stdout_reports_process_exit_after_readiness() {
        let (ready_sender, ready_receiver) = mpsc::channel();
        let (exit_sender, exit_receiver) = mpsc::channel();

        forward_runtime_stdout(
            BufReader::new(Cursor::new(b"{\"port\":43123}\n".as_slice())),
            ready_sender,
            exit_sender,
        );

        assert_eq!(
            ready_receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
            Ok("{\"port\":43123}".to_owned())
        );
        assert!(exit_receiver.recv_timeout(Duration::from_secs(1)).is_ok());
    }

    /// A category with no guidance is a category that sends the operator back
    /// to a log file, which is what P08.03 exists to stop. The keychain case
    /// is also the one that has to keep saying there is no password to type.
    #[test]
    fn actionable_startup_categories_have_operator_guidance() {
        for code in [
            "KEYCHAIN_ACCESS_DENIED",
            "RUNTIME_STARTUP_FAILED",
            "RUNTIME_NETWORK_FAILED",
        ] {
            let guidance = startup_guidance(code)
                .unwrap_or_else(|| panic!("{code} falls back to the opaque message"));
            assert!(guidance.len() > 80, "{code} guidance is too thin to act on");
        }
        assert!(startup_guidance("KEYCHAIN_ACCESS_DENIED")
            .unwrap()
            .contains("no\nworkspace password to enter"));
        assert!(startup_guidance("KEYCHAIN_ACCESS_DENIED")
            .unwrap()
            .contains("Do not delete the keychain item"));
        assert!(startup_guidance("STARTUP_FAILED").is_none());
        assert!(startup_guidance("WORKSPACE_ACCESS_FAILED").is_none());
    }

    #[test]
    fn resolve_env_precedence() {
        std::env::set_var("NOMO_TEST", "nomo");
        std::env::set_var("VOID_TEST", "void");
        assert_eq!(
            resolve_env("NOMO_TEST", "VOID_TEST"),
            Some("nomo".to_string())
        );

        std::env::remove_var("NOMO_TEST");
        assert_eq!(
            resolve_env("NOMO_TEST", "VOID_TEST"),
            Some("void".to_string())
        );

        std::env::set_var("NOMO_TEST", "");
        assert_eq!(resolve_env("NOMO_TEST", "VOID_TEST"), Some("".to_string()));

        std::env::remove_var("NOMO_TEST");
        std::env::remove_var("VOID_TEST");
        assert_eq!(resolve_env("NOMO_TEST", "VOID_TEST"), None);
    }
}
