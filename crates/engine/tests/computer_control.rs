use engine::{
    AgentApprovalDecision, AgentSendRequest, AgentStreamEvent, AiProviderInput, Engine,
    VoiceControl,
};
use engine_ai::ProviderKind;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(name: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("elucid-{name}-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn spawn_mock_openai(replies: Vec<String>) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        for reply in replies {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut buf = [0u8; 65536];
            let _ = stream.read(&mut buf);
            let payload = serde_json::json!({
                "choices": [{
                    "delta": { "content": reply },
                    "finish_reason": "stop"
                }]
            });
            let body = format!("data: {payload}\n\ndata: [DONE]\n\n");
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    (format!("http://{addr}/v1"), handle)
}

#[tokio::test]
async fn voice_agent_runs_shell_local_files_windows_clipboard_and_watcher_without_project() {
    let data = temp_dir("voice-computer-data");
    let scratch = temp_dir("voice-computer-scratch");
    let file_path = scratch.join("nested/note.txt");
    let engine = Engine::new(&data).unwrap();
    let session = engine.agent_create_voice_session().await.unwrap();

    let (base_url, server) = spawn_mock_openai(vec![
        format!(
            "Writing note.\n```engine-tool\n{{\"tool\":\"write_local_file\",\"arguments\":{{\"path\":\"{}\",\"content\":\"hej åäö\"}}}}\n```",
            file_path.display()
        ),
        format!(
            "Checking with shell.\n```engine-tool\n{{\"tool\":\"run_shell\",\"arguments\":{{\"command\":\"cat '{}' | tr a-z A-Z\"}}}}\n```",
            file_path.display()
        ),
        format!(
            "Reading back.\n```engine-tool\n{{\"tool\":\"read_local_file\",\"arguments\":{{\"path\":\"{}\"}}}}\n```",
            file_path.display()
        ),
        "Listing windows.\n```engine-tool\n{\"tool\":\"list_windows\",\"arguments\":{}}\n```".to_owned(),
        "Saving routine.\n```engine-tool\n{\"tool\":\"save_routine\",\"arguments\":{\"trigger\":\"demo setup\",\"steps\":[\"what time is it\"]}}\n```".to_owned(),
        format!(
            "Setting watch.\n```engine-tool\n{{\"tool\":\"watch_condition\",\"arguments\":{{\"kind\":\"process_exited\",\"target\":\"{}\",\"message\":\"done\"}}}}\n```",
            999_999_999
        ),
        "All done! Verified end to end.".to_owned(),
    ]);

    let profile = engine
        .ai_save_provider(AiProviderInput {
            id: Some("mock-local".to_owned()),
            name: "Mock Local".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url,
            model: "mock-model".to_owned(),
            timeout_ms: 5000,
            context_tokens: 16384,
            is_default: true,
        })
        .unwrap();

    let engine_for_approvals = engine.clone();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let approved = Arc::new(Mutex::new(Vec::<String>::new()));
    let approved_clone = approved.clone();
    let send_engine = engine.clone();
    let send_task = tokio::spawn(async move {
        send_engine
            .agent_send_voice(
                AgentSendRequest {
                    session_id: session.id,
                    prompt: "Write a note, verify via shell, list windows, save routine, watch"
                        .to_owned(),
                    profile_id: Some(profile.id),
                    consent_remote: false,
                    skill_activations: vec![],
                    context_items: vec![],
                    images: vec![],
                },
                tx,
            )
            .await
    });

    let mut final_text = String::new();
    let mut done = false;
    let mut tool_outputs = Vec::new();
    while let Some(event) = rx.recv().await {
        match event {
            AgentStreamEvent::ApprovalRequested { call_id, tool, .. } => {
                approved_clone.lock().unwrap().push(tool);
                engine_for_approvals
                    .agent_approve(&call_id, AgentApprovalDecision::Approve)
                    .unwrap();
            }
            AgentStreamEvent::Message { message } if message.role == "tool" => {
                tool_outputs.push(message.content);
            }
            AgentStreamEvent::Message { message } if message.role == "assistant" => {
                final_text = message.content;
            }
            AgentStreamEvent::Done { .. } => {
                done = true;
                break;
            }
            AgentStreamEvent::Error { message, .. } => {
                panic!("Unexpected agent error: {message}");
            }
            _ => {}
        }
    }

    send_task.await.unwrap().unwrap();
    server.join().unwrap();
    assert!(done);
    assert!(final_text.contains("All done!"));
    assert_eq!(fs::read_to_string(&file_path).unwrap(), "hej åäö");
    assert_eq!(
        *approved.lock().unwrap(),
        vec!["write_local_file", "run_shell", "read_local_file"]
    );
    assert!(tool_outputs.iter().any(|o| o.contains("HEJ")));
    assert!(tool_outputs.iter().any(|o| o.contains("hej åäö")));
    assert!(tool_outputs.iter().any(|o| o.contains("windows")
        || o.contains("window control is not available")
        || o.contains("osascript")));
    assert!(tool_outputs.iter().any(|o| o.contains("demo setup")));
    assert!(
        tool_outputs
            .iter()
            .any(|o| o.contains("Watching in the background"))
    );
    assert_eq!(engine.list_routines().unwrap().len(), 1);

    let _ = fs::remove_dir_all(&data);
    let _ = fs::remove_dir_all(&scratch);
}

#[tokio::test]
async fn voice_agent_self_corrects_a_malformed_tool_block() {
    let data = temp_dir("voice-retry-data");
    let engine = Engine::new(&data).unwrap();
    let session = engine.agent_create_voice_session().await.unwrap();

    let (base_url, server) = spawn_mock_openai(vec![
        "Trying.\n```engine-tool\n{\"action\":\"click\",\"ref\":\"e1-3\"}\n```".to_owned(),
        "Fixed it and ready.".to_owned(),
    ]);

    let profile = engine
        .ai_save_provider(AiProviderInput {
            id: Some("mock-retry".to_owned()),
            name: "Mock Retry".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url,
            model: "mock-model".to_owned(),
            timeout_ms: 5000,
            context_tokens: 16384,
            is_default: true,
        })
        .unwrap();

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let send_engine = engine.clone();
    let send_task = tokio::spawn(async move {
        send_engine
            .agent_send_voice(
                AgentSendRequest {
                    session_id: session.id,
                    prompt: "Press accept".to_owned(),
                    profile_id: Some(profile.id),
                    consent_remote: false,
                    skill_activations: vec![],
                    context_items: vec![],
                    images: vec![],
                },
                tx,
            )
            .await
    });

    let mut final_text = String::new();
    let mut saw_error = false;
    while let Some(event) = rx.recv().await {
        match event {
            AgentStreamEvent::Message { message } if message.role == "assistant" => {
                final_text = message.content;
            }
            AgentStreamEvent::Error { message, .. } => {
                saw_error = true;
                eprintln!("ERROR: {message}");
                break;
            }
            AgentStreamEvent::Done { .. } => break,
            _ => {}
        }
    }

    send_task.await.unwrap().unwrap();
    server.join().unwrap();
    assert!(
        !saw_error,
        "should self-correct instead of emitting malformed_tool error"
    );
    assert_eq!(final_text, "Fixed it and ready.");
    let _ = fs::remove_dir_all(&data);
}

#[tokio::test]
async fn voice_routines_and_reminders_persist_and_run_end_to_end() {
    let data = temp_dir("voice-routines-data");
    let engine = Engine::new(&data).unwrap();

    let saved = engine
        .add_routine("work mode", vec!["what time is it".to_owned()])
        .unwrap();
    assert_eq!(engine.list_routines().unwrap()[0].id, saved.id);
    assert!(engine.remove_routine(&saved.id).unwrap());

    let outcome = engine
        .voice_typed("Can you remind me to stretch in 50 minutes?".to_owned())
        .await
        .unwrap();
    assert!(outcome.rest.is_empty());
    let schedules = engine.list_schedules().unwrap();
    assert_eq!(schedules.len(), 1);
    assert_eq!(schedules[0].command, "stretch");
    assert_eq!(schedules[0].delay_minutes, Some(50));

    let r_out = engine
        .voice_typed("When I say morning focus, what time is it".to_owned())
        .await
        .unwrap();
    assert!(r_out.rest.is_empty());
    assert_eq!(engine.list_routines().unwrap()[0].trigger, "morning focus");

    let run_out = engine
        .voice_typed("morning focus".to_owned())
        .await
        .unwrap();
    assert!(run_out.rest.is_empty());
    assert!(!run_out.done.is_empty());

    let daily = engine
        .voice_typed("Every day at 9:00 take medicine".to_owned())
        .await
        .unwrap();
    assert!(daily.rest.is_empty());
    assert!(
        engine
            .list_schedules()
            .unwrap()
            .iter()
            .any(|s| s.repeat == "daily" && s.command == "take medicine")
    );

    let caps = engine.computer_capabilities();
    assert!(caps.shell && caps.local_files);

    let stop = engine.voice_typed("stop".to_owned()).await.unwrap();
    assert_eq!(stop.control, Some(VoiceControl::Stop));

    let _ = fs::remove_dir_all(&data);
}

#[tokio::test]
#[ignore = "requires live Wayland/Hyprland desktop with /dev/uinput, grim, tesseract, and GTK3"]
async fn live_click_text_clicks_a_real_gtk_button() {
    let data = temp_dir("voice-live-click-data");
    let proof = std::env::temp_dir().join(format!(
        "elucid-live-click-proof-{}.txt",
        std::process::id()
    ));
    let _ = fs::remove_file(&proof);

    let gtk_code = format!(
        "import gi\n\
         gi.require_version('Gtk', '3.0')\n\
         from gi.repository import Gtk, Gdk\n\
         win = Gtk.Window(title='ELUCID_LIVE_CLICK_BTN')\n\
         win.set_default_size(420, 220)\n\
         css = Gtk.CssProvider()\n\
         css.load_from_data(b'window {{ background: #1e293b; }} button {{ font-size: 30px; padding: 24px 40px; background: #ffffff; color: #0f172a; font-weight: bold; }}')\n\
         Gtk.StyleContext.add_provider_for_screen(Gdk.Screen.get_default(), css, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)\n\
         btn = Gtk.Button(label='ZebraRejectButton')\n\
         def on_click(_):\n    open({:?}, 'w').write('CLICKED_BY_RUST_ENGINE')\n    Gtk.main_quit()\n\
         btn.connect('clicked', on_click)\n\
         win.add(btn)\n\
         win.connect('destroy', Gtk.main_quit)\n\
         win.show_all()\n\
         Gtk.main()\n",
        proof.to_string_lossy()
    );

    let orig_addr = std::process::Command::new("hyprctl")
        .args([
            "repl",
            "local w = hl.get_active_window() return w and tostring(w.address) or ''",
        ])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default();

    let mut gtk_proc = std::process::Command::new("python3")
        .args(["-c", &gtk_code])
        .spawn()
        .expect("spawn GTK window");

    // Wait for window to map and focus it
    for _ in 0..40 {
        let out = std::process::Command::new("hyprctl")
            .args([
                "repl",
                "for _, w in ipairs(hl.get_windows()) do if w.title == 'ELUCID_LIVE_CLICK_BTN' then hl.dispatch(hl.dsp.focus({ window = w })) return 'OK' end end return ''",
            ])
            .output()
            .unwrap();
        if String::from_utf8_lossy(&out.stdout).contains("OK") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    std::thread::sleep(std::time::Duration::from_millis(350));

    let engine = Engine::new(&data).unwrap();
    let session = engine.agent_create_voice_session().await.unwrap();
    let (base_url, server) = spawn_mock_openai(vec![
        "Clicking the button.\n```engine-tool\n{\"tool\":\"click_text\",\"arguments\":{\"text\":\"ZebraRejectButton\"}}\n```".to_owned(),
        "Clicked ZebraRejectButton.".to_owned(),
    ]);
    let profile = engine
        .ai_save_provider(AiProviderInput {
            id: Some("mock-live-click".to_owned()),
            name: "Mock Live Click".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url,
            model: "mock-model".to_owned(),
            timeout_ms: 5000,
            context_tokens: 16384,
            is_default: true,
        })
        .unwrap();

    let engine_for_approvals = engine.clone();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let send_engine = engine.clone();
    let send_task = tokio::spawn(async move {
        send_engine
            .agent_send_voice(
                AgentSendRequest {
                    session_id: session.id,
                    prompt: "Press ZebraRejectButton".to_owned(),
                    profile_id: Some(profile.id),
                    consent_remote: false,
                    skill_activations: vec![],
                    context_items: vec![],
                    images: vec![],
                },
                tx,
            )
            .await
    });

    while let Some(event) = rx.recv().await {
        match event {
            AgentStreamEvent::ApprovalRequested { call_id, .. } => {
                engine_for_approvals
                    .agent_approve(&call_id, AgentApprovalDecision::Approve)
                    .unwrap();
            }
            AgentStreamEvent::Done { .. } => break,
            AgentStreamEvent::Error { message, .. } => panic!("Agent error: {message}"),
            _ => {}
        }
    }

    send_task.await.unwrap().unwrap();
    server.join().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    let _ = gtk_proc.kill();
    let _ = gtk_proc.wait();

    if !orig_addr.is_empty() {
        let _ = std::process::Command::new("hyprctl")
            .args([
                "repl",
                &format!(
                    "for _, w in ipairs(hl.get_windows()) do if tostring(w.address) == '{orig_addr}' then hl.dispatch(hl.dsp.focus({{ window = w }})) end end return 'OK'"
                ),
            ])
            .output();
    }

    let got = fs::read_to_string(&proof).expect("Real Rust click_text must click the GTK button!");
    assert_eq!(got, "CLICKED_BY_RUST_ENGINE");
    let _ = fs::remove_file(&proof);
    let _ = fs::remove_dir_all(&data);
}

#[tokio::test]
#[ignore = "requires real webcam (/dev/video0) and ffmpeg"]
async fn live_camera_capture_and_system_info_work() {
    let data = temp_dir("voice-live-cam");
    let engine = Engine::new(&data).unwrap();
    let cams = engine.list_cameras();
    assert!(!cams.is_empty(), "expected at least one RGB webcam");
    println!("Detected cameras: {cams:?}");
    let cap = engine.capture_camera(None).expect("webcam capture failed");
    assert!(cap.data_url.starts_with("data:image/jpeg;base64,"));
    assert!(
        cap.bytes > 1_000,
        "expected real JPEG > 1KB, got {}",
        cap.bytes
    );
    println!(
        "Live webcam captured: {} ({} bytes from {})",
        cap.device_name, cap.bytes, cap.device
    );

    // Also test system_info end-to-end through voice agent
    let session = engine.agent_create_voice_session().await.unwrap();
    let (base_url, server) = spawn_mock_openai(vec![
        "Checking your system.\n```engine-tool\n{\"tool\":\"system_info\",\"arguments\":{}}\n```"
            .to_owned(),
        "Checked system status.".to_owned(),
    ]);
    let profile = engine
        .ai_save_provider(AiProviderInput {
            id: Some("mock-sys".to_owned()),
            name: "Mock Sys".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url,
            model: "mock-model".to_owned(),
            timeout_ms: 5000,
            context_tokens: 16384,
            is_default: true,
        })
        .unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let send_engine = engine.clone();
    let send_task = tokio::spawn(async move {
        send_engine
            .agent_send_voice(
                AgentSendRequest {
                    session_id: session.id,
                    prompt: "Why is my laptop loud?".to_owned(),
                    profile_id: Some(profile.id),
                    consent_remote: false,
                    skill_activations: vec![],
                    context_items: vec![],
                    images: vec![cap.data_url],
                },
                tx,
            )
            .await
    });
    let mut tool_out = String::new();
    while let Some(ev) = rx.recv().await {
        match ev {
            AgentStreamEvent::Message { message } if message.role == "tool" => {
                tool_out = message.content;
            }
            AgentStreamEvent::Done { .. } => break,
            AgentStreamEvent::Error { message, .. } => panic!("error: {message}"),
            _ => {}
        }
    }
    send_task.await.unwrap().unwrap();
    server.join().unwrap();
    assert!(tool_out.contains("topCpuProcesses") && tool_out.contains("cameras"));
    println!("Live system_info output: {tool_out}");
    let _ = fs::remove_dir_all(&data);
}

#[tokio::test]
#[ignore = "requires real webcam (/dev/video0) and ffmpeg"]
async fn live_camera_stream_emits_real_time_frames_and_stops_cleanly() {
    let data = temp_dir("voice-live-cam-stream");
    let engine = Engine::new(&data).unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    engine
        .camera_live_start(None, tx)
        .expect("start live camera");

    let mut frames = 0usize;
    let mut ready_name = String::new();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline && frames < 4 {
        if let Ok(Some(ev)) =
            tokio::time::timeout(std::time::Duration::from_secs(2), rx.recv()).await
        {
            match ev {
                engine::CameraLiveEvent::Ready { device_name, .. } => ready_name = device_name,
                engine::CameraLiveEvent::Frame {
                    bytes,
                    change_score,
                    ..
                } => {
                    frames += 1;
                    println!(
                        "Live stream frame #{frames}: {bytes} bytes, change={change_score:.3}"
                    );
                }
                engine::CameraLiveEvent::Stopped { error } => {
                    panic!("stream stopped early: {error:?}")
                }
            }
        }
    }
    assert!(!ready_name.is_empty(), "expected Ready event");
    assert!(frames >= 4, "expected >=4 live frames, got {frames}");

    // Verify 0ms capture_camera reuse while live stream is active!
    let t0 = std::time::Instant::now();
    let snap = engine.capture_camera(None).expect("instant live frame");
    let elapsed_ms = t0.elapsed().as_millis();
    println!(
        "0ms live capture_camera took {elapsed_ms}ms ({} bytes)",
        snap.bytes
    );
    assert!(
        elapsed_ms < 50,
        "expected instant cached live frame, took {elapsed_ms}ms"
    );

    engine.camera_live_stop();
    let _ = fs::remove_dir_all(&data);
}

#[tokio::test]
#[ignore = "requires live Wayland/Hyprland desktop with /dev/uinput, grim, tesseract, ffmpeg, and GTK3"]
async fn live_cookie_dialog_clicks_colored_i_accept_button_not_prose() {
    let data = temp_dir("voice-live-cookie");
    let proof =
        std::env::temp_dir().join(format!("elucid-cookie-proof-{}.txt", std::process::id()));
    let _ = fs::remove_file(&proof);

    let gtk_code = format!(
        concat!(
            "import base64, gi\n",
            "gi.require_version('Gtk', '3.0')\n",
            "gi.require_version('WebKit2', '4.1')\n",
            "from gi.repository import Gtk, WebKit2\n",
            "win = Gtk.Window(title='ELUCID_COOKIE_TEST')\n",
            "win.set_default_size(640, 420)\n",
            "wv = WebKit2.WebView()\n",
            "html = base64.b64decode('PCFkb2N0eXBlIGh0bWw+CjxodG1sPjxib2R5IHN0eWxlPSJtYXJnaW46MDtwYWRkaW5nOjQ4cHg7YmFja2dyb3VuZDojZjhmYWZjO2ZvbnQtZmFtaWx5OnNhbnMtc2VyaWY7Y29sb3I6IzBmMTcyYSI+CiAgPGRpdiBzdHlsZT0ibWF4LXdpZHRoOjU2MHB4O2JhY2tncm91bmQ6I2ZmZjtwYWRkaW5nOjI4cHg7Ym9yZGVyLXJhZGl1czoxNnB4O2JveC1zaGFkb3c6MCA4cHggMzBweCByZ2JhKDAsMCwwLDAuMTIpIj4KICAgIDxoMiBzdHlsZT0ibWFyZ2luOjAgMCAxMnB4O2ZvbnQtc2l6ZToyMHB4Ij5XZSB2YWx1ZSB5b3VyIHByaXZhY3k8L2gyPgogICAgPHAgc3R5bGU9ImZvbnQtc2l6ZToxNHB4O2xpbmUtaGVpZ2h0OjEuNTU7Y29sb3I6IzMzNDE1NSI+CiAgICAgIFlvdXIgZGV2aWNlLiBTZWxlY3RpbmcgSSBBY2NlcHQgZW5hYmxlcyB0cmFja2luZyB0ZWNobm9sb2dpZXMgdG8gc3VwcG9ydCB0aGUgcHVycG9zZXMgc2hvd24gdW5kZXIgb3VyIHByaXZhY3kgbm90aWNlLgogICAgPC9wPgogICAgPGRpdiBzdHlsZT0ibWFyZ2luLXRvcDoyNHB4O2Rpc3BsYXk6ZmxleDtnYXA6MTJweDtqdXN0aWZ5LWNvbnRlbnQ6ZmxleC1lbmQiPgogICAgICA8YnV0dG9uIHN0eWxlPSJiYWNrZ3JvdW5kOiNlMmU4ZjA7Y29sb3I6IzBmMTcyYTtib3JkZXI6MDtib3JkZXItcmFkaXVzOjk5OXB4O3BhZGRpbmc6MTFweCAyMnB4O2ZvbnQtc2l6ZToxNHB4O2ZvbnQtd2VpZ2h0OjcwMCI+UmVqZWN0IGFsbDwvYnV0dG9uPgogICAgICA8YnV0dG9uIG9uY2xpY2s9ImRvY3VtZW50LnRpdGxlPSdDTElDS0VEX09LJyIgc3R5bGU9ImJhY2tncm91bmQ6I2VhNTgwYztjb2xvcjojZmZmZmZmO2JvcmRlcjowO2JvcmRlci1yYWRpdXM6OTk5cHg7cGFkZGluZzoxMXB4IDI2cHg7Zm9udC1zaXplOjE0cHg7Zm9udC13ZWlnaHQ6NzAwIj5JIEFjY2VwdDwvYnV0dG9uPgogICAgPC9kaXY+CiAgPC9kaXY+CjwvYm9keT48L2h0bWw+').decode()\n",
            "def on_title(view, _):\n",
            "    if view.get_title() == 'CLICKED_OK':\n",
            "        open({:?}, 'w').write('CLICKED_REAL_I_ACCEPT_BUTTON')\n",
            "        Gtk.main_quit()\n",
            "wv.connect('notify::title', on_title)\n",
            "wv.load_html(html, 'http://localhost/')\n",
            "win.add(wv)\n",
            "win.connect('destroy', Gtk.main_quit)\n",
            "win.show_all()\n",
            "Gtk.main()\n"
        ),
        proof.to_string_lossy()
    );

    let orig_addr = std::process::Command::new("hyprctl")
        .args([
            "repl",
            "local w = hl.get_active_window() return w and tostring(w.address) or ''",
        ])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default();

    let mut gtk_proc = std::process::Command::new("python3")
        .args(["-c", &gtk_code])
        .spawn()
        .expect("spawn cookie dialog");

    for _ in 0..40 {
        let out = std::process::Command::new("hyprctl")
            .args([
                "repl",
                "for _, w in ipairs(hl.get_windows()) do if w.title == 'ELUCID_COOKIE_TEST' then hl.dispatch(hl.dsp.focus({ window = w })) return 'OK' end end return ''",
            ])
            .output()
            .unwrap();
        if String::from_utf8_lossy(&out.stdout).contains("OK") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    std::thread::sleep(std::time::Duration::from_millis(400));

    // Float the cookie dialog so it stays visible on top (not hidden behind maximized kitty)!
    let _ = std::process::Command::new("hyprctl")
        .args([
            "repl",
            "for _, w in ipairs(hl.get_windows()) do if w.title == 'ELUCID_COOKIE_TEST' then hl.dispatch(hl.dsp.window.float({ window = w, action = 'set' })) hl.dispatch(hl.dsp.focus({ window = w })) return 'OK' end end return ''",
        ])
        .output();
    std::thread::sleep(std::time::Duration::from_millis(850));

    let engine = Engine::new(&data).unwrap();
    let session = engine.agent_create_voice_session().await.unwrap();
    let (base_url, server) = spawn_mock_openai(vec![
        "Clicking I Accept.\n```engine-tool\n{\"tool\":\"click_text\",\"arguments\":{\"text\":\"I Accept\"}}\n```".to_owned(),
        "Accepted cookies.".to_owned(),
    ]);
    let profile = engine
        .ai_save_provider(AiProviderInput {
            id: Some("mock-cookie".to_owned()),
            name: "Mock Cookie".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url,
            model: "mock-model".to_owned(),
            timeout_ms: 5000,
            context_tokens: 16384,
            is_default: true,
        })
        .unwrap();

    let engine_for_approvals = engine.clone();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let send_engine = engine.clone();
    let send_task = tokio::spawn(async move {
        send_engine
            .agent_send_voice(
                AgentSendRequest {
                    session_id: session.id,
                    prompt: "Press I Accept".to_owned(),
                    profile_id: Some(profile.id),
                    consent_remote: false,
                    skill_activations: vec![],
                    context_items: vec![],
                    images: vec![],
                },
                tx,
            )
            .await
    });

    while let Some(ev) = rx.recv().await {
        match ev {
            AgentStreamEvent::ApprovalRequested {
                call_id, summary, ..
            } => {
                println!("Approval summary: {summary}");
                engine_for_approvals
                    .agent_approve(&call_id, AgentApprovalDecision::Approve)
                    .unwrap();
            }
            AgentStreamEvent::Done { .. } => break,
            AgentStreamEvent::Error { message, .. } => panic!("Agent error: {message}"),
            _ => {}
        }
    }

    send_task.await.unwrap().unwrap();
    server.join().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    let _ = gtk_proc.kill();
    let _ = gtk_proc.wait();

    if !orig_addr.is_empty() {
        let _ = std::process::Command::new("hyprctl")
            .args([
                "repl",
                &format!(
                    "for _, w in ipairs(hl.get_windows()) do if tostring(w.address) == '{orig_addr}' then hl.dispatch(hl.dsp.focus({{ window = w }})) end end return 'OK'"
                ),
            ])
            .output();
    }

    let got = fs::read_to_string(&proof)
        .expect("Colored 'I Accept' button MUST be clicked (not the prose paragraph)!");
    assert_eq!(got, "CLICKED_REAL_I_ACCEPT_BUTTON");
    let _ = fs::remove_file(&proof);
    let _ = fs::remove_dir_all(&data);
}
