use super::*;

#[tokio::test]
async fn stderr_reader_does_not_outlive_successful_process() {
    let task = tokio::spawn(future::pending::<Vec<u8>>());
    let abort = task.abort_handle();
    #[cfg(unix)]
    let status = {
        use std::os::unix::process::ExitStatusExt;
        ExitStatus::from_raw(0)
    };
    #[cfg(windows)]
    let status = {
        use std::os::windows::process::ExitStatusExt;
        ExitStatus::from_raw(0)
    };
    check_exit_status(Ok(status), Some(task)).await.unwrap();
    assert!(abort.is_finished(), "El lector no debe quedar ejecutandose");
}

#[tokio::test]
async fn stderr_reader_has_a_deadline_and_is_reaped() {
    let task = tokio::spawn(future::pending::<Vec<u8>>());
    let abort = task.abort_handle();
    let result = tokio::time::timeout(Duration::from_secs(3), read_stderr(Some(task))).await;
    assert!(
        result.is_ok(),
        "El cierre no debe esperar indefinidamente EOF"
    );
    assert!(
        abort.is_finished(),
        "El lector debe recogerse al vencer el plazo"
    );
}

#[test]
fn stderr_does_not_expose_media_url_tokens() {
    let summary = summarize_stderr(
        b"Error al abrir https://media.example/video?token=CANARY_FAKE_TOKEN\nfallo de conexion",
    )
    .unwrap();
    assert!(!summary.contains("CANARY_FAKE_TOKEN"));
    assert!(summary.contains("fallo de conexion"));
}

#[tokio::test]
#[ignore = "Requires FFmpeg and ffprobe; run explicitly in CI"]
async fn ffmpeg_smoke_records_playable_timed_clip() {
    let root = std::env::temp_dir().join(format!(
        "cbrec_ffmpeg_smoke_{}_{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap()
    ));
    tokio::fs::create_dir_all(&root).await.unwrap();
    let source = root.join("source.mp4");
    let destination = root.join("clip.mp4");
    let generated = tokio::process::Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=64x64:r=10",
            "-t",
            "2",
            "-c:v",
            "mpeg4",
        ])
        .arg(&source)
        .output()
        .await
        .expect("FFmpeg must be installed");
    assert!(
        generated.status.success(),
        "{}",
        String::from_utf8_lossy(&generated.stderr)
    );

    run_ffmpeg(
        Path::new("ffmpeg"),
        source.to_str().unwrap(),
        &destination,
        Some(1),
        0,
        None,
    )
    .await
    .unwrap();
    let probe = tokio::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=nw=1:nk=1",
        ])
        .arg(&destination)
        .output()
        .await
        .expect("ffprobe must be installed");
    assert!(
        probe.status.success(),
        "{}",
        String::from_utf8_lossy(&probe.stderr)
    );
    let duration: f64 = String::from_utf8(probe.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(
        (0.9..=1.2).contains(&duration),
        "Unexpected clip duration: {duration}"
    );

    let recorded = tokio::fs::read(&destination).await.unwrap();
    assert!(
        !recorded.windows(4).any(|part| part == b"moof"),
        "la grabación final debe ser MP4 normal para que los reproductores busquen bien"
    );

    let fragmented = root.join("fragmented.mp4");
    let status = tokio::process::Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&source)
        .args(["-t", "1", "-c", "copy"])
        .args(recording_format_args(&fragmented))
        .arg(&fragmented)
        .status()
        .await
        .unwrap();
    assert!(status.success());
    let bytes = tokio::fs::read(&fragmented).await.unwrap();
    let mut offset = 0;
    let mut fragment_end = None;
    while offset + 8 <= bytes.len() {
        let size = u32::from_be_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
        assert!(size >= 8 && offset + size <= bytes.len());
        if &bytes[offset + 4..offset + 8] == b"mdat" {
            fragment_end = Some(offset + size);
            break;
        }
        offset += size;
    }
    // Simula el archivo persistido hasta el primer fragmento, sin el cierre final.
    let interrupted = root.join("interrupted.mp4");
    tokio::fs::write(
        &interrupted,
        &bytes[..fragment_end.expect("falta contenido multimedia")],
    )
    .await
    .unwrap();
    let decoded = tokio::process::Command::new("ffmpeg")
        .args(["-v", "error", "-xerror", "-i"])
        .arg(&interrupted)
        .args(["-f", "framehash", "-"])
        .output()
        .await
        .unwrap();
    assert!(
        decoded.status.success(),
        "{}",
        String::from_utf8_lossy(&decoded.stderr)
    );
    assert!(String::from_utf8_lossy(&decoded.stdout)
        .lines()
        .any(|line| !line.starts_with('#') && !line.trim().is_empty()));

    let live = root.join("live.mp4");
    let mut child = tokio::process::Command::new("ffmpeg")
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .args(["-v", "error", "-re", "-stream_loop", "-1", "-i"])
        .arg(&source)
        .args(["-c", "copy"])
        .args(recording_format_args(&live))
        .arg(&live)
        .spawn()
        .unwrap();
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            if tokio::fs::metadata(&live)
                .await
                .is_ok_and(|metadata| metadata.len() >= fragment_end.unwrap() as u64)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("no se persistieron fragmentos durante la grabacion");
    child.kill().await.unwrap();
    child.wait().await.unwrap();
    let probe = tokio::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-count_packets",
            "-show_entries",
            "stream=nb_read_packets",
            "-of",
            "csv=p=0",
        ])
        .arg(&live)
        .output()
        .await
        .unwrap();
    assert!(
        probe.status.success(),
        "{}",
        String::from_utf8_lossy(&probe.stderr)
    );
    assert!(
        String::from_utf8_lossy(&probe.stdout)
            .trim()
            .parse::<u64>()
            .unwrap()
            > 0
    );
    tokio::fs::remove_dir_all(root).await.unwrap();
}

#[tokio::test]
#[ignore = "Requiere FFmpeg y ffprobe; ejecutar explícitamente en CI"]
async fn transient_hls_segment_failure_keeps_all_video_packets() {
    assert_hls_recording_recovers(false, false).await;
}

#[tokio::test]
#[ignore = "Requiere FFmpeg y ffprobe; ejecutar explícitamente en CI"]
async fn partial_hls_segment_is_reported_and_preserved() {
    assert_hls_recording_recovers(true, false).await;
}

#[tokio::test]
#[ignore = "Requiere FFmpeg y ffprobe; ejecutar explícitamente en CI"]
async fn buffered_hls_relay_recovers_partial_segments_without_losing_frames() {
    assert_hls_recording_recovers(true, true).await;
}

#[tokio::test]
#[ignore = "Requiere FFmpeg y ffprobe; ejecutar explícitamente en CI"]
async fn buffered_hls_relay_retries_http_failures_without_changing_frames() {
    assert_hls_recording_recovers(false, true).await;
}

async fn assert_hls_recording_recovers(truncate_segment: bool, buffered: bool) {
    use std::collections::HashMap;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    let root = std::env::temp_dir().join(format!(
        "cbrec_hls_retry_{}_{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap()
    ));
    tokio::fs::create_dir_all(&root).await.unwrap();
    let source = root.join("source.m3u8");
    let generated = tokio::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=64x64:rate=10",
            "-t",
            "12",
            "-c:v",
            "mpeg2video",
            "-g",
            "10",
            "-sc_threshold",
            "1000000000",
            "-f",
            "hls",
            "-hls_time",
            "1",
            "-hls_list_size",
            "0",
            "-hls_segment_filename",
        ])
        .arg(root.join("seg%d.ts"))
        .arg(&source)
        .output()
        .await
        .unwrap();
    assert!(
        generated.status.success(),
        "{}",
        String::from_utf8_lossy(&generated.stderr)
    );
    let mut assets = HashMap::new();
    let mut files = tokio::fs::read_dir(&root).await.unwrap();
    while let Some(file) = files.next_entry().await.unwrap() {
        assets.insert(
            format!("/{}", file.file_name().to_string_lossy()),
            tokio::fs::read(file.path()).await.unwrap(),
        );
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/source.m3u8", listener.local_addr().unwrap());
    let attempts = Arc::new(AtomicUsize::new(0));
    let count = attempts.clone();
    let playlist_attempts = Arc::new(AtomicUsize::new(0));
    let playlist_count = playlist_attempts.clone();
    let server = tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            while !request.windows(4).any(|p| p == b"\r\n\r\n") {
                let mut buffer = [0; 1024];
                let size = socket.read(&mut buffer).await.unwrap();
                if size == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..size]);
                assert!(request.len() < 8192);
            }
            let request = String::from_utf8_lossy(&request);
            let path = request.split_whitespace().nth(1).unwrap_or("");
            let attempt = if path == "/seg8.ts" {
                count.fetch_add(1, Ordering::SeqCst)
            } else {
                usize::MAX
            };
            let failing = !truncate_segment && attempt < 5;
            let truncated = truncate_segment && attempt == 0;
            let master_failed =
                path == "/source.m3u8" && playlist_count.fetch_add(1, Ordering::SeqCst) == 0;
            let (status, body) = if failing || master_failed {
                ("503 Service Unavailable", &[][..])
            } else if let Some(body) = assets.get(path) {
                ("200 OK", body.as_slice())
            } else {
                ("404 Not Found", &[][..])
            };
            let start = request
                .lines()
                .filter_map(|line| line.split_once(':'))
                .find(|(key, _)| key.eq_ignore_ascii_case("range"))
                .and_then(|(_, range)| range.trim().strip_prefix("bytes="))
                .and_then(|range| range.split('-').next())
                .and_then(|start| start.parse::<usize>().ok())
                .unwrap_or(0);
            let (status, range) = if status == "200 OK" && start > 0 {
                (
                    "206 Partial Content",
                    format!(
                        "Content-Range: bytes {start}-{}/{}\r\n",
                        body.len() - 1,
                        body.len()
                    ),
                )
            } else {
                (status, String::new())
            };
            let served = &body[start.min(body.len())..];
            let header = format!(
                "HTTP/1.1 {status}\r\n{range}Content-Length: {}\r\nConnection: close\r\n\r\n",
                served.len()
            );
            if socket.write_all(header.as_bytes()).await.is_ok() {
                let bytes = if truncated {
                    &served[..served.len() / 2]
                } else {
                    served
                };
                let _ = socket.write_all(bytes).await;
            }
        }
    });
    let relay = if buffered {
        Some(
            super::super::hls_relay::HlsRelay::start(reqwest::Client::new(), &url, None, None)
                .await
                .unwrap(),
        )
    } else {
        None
    };
    let input = relay
        .as_ref()
        .map_or(url.as_str(), |relay| relay.url.as_str());
    let destination = root.join("recording.mp4");
    let result = tokio::time::timeout(
        Duration::from_secs(30),
        run_ffmpeg(Path::new("ffmpeg"), input, &destination, None, 0, None),
    )
    .await;
    server.abort();
    let result = result.unwrap();
    if truncate_segment && !buffered {
        let error = result.unwrap_err().to_string();
        assert!(
            error.contains("paquetes corruptos o segmentos perdidos"),
            "{error}"
        );
        assert!(tokio::fs::metadata(&destination).await.unwrap().len() > 0);
        tokio::fs::remove_dir_all(root).await.unwrap();
        return;
    }
    result.unwrap();
    let probe = tokio::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-count_packets",
            "-show_entries",
            "stream=nb_read_packets",
            "-of",
            "json",
        ])
        .arg(&destination)
        .output()
        .await
        .unwrap();
    assert!(
        probe.status.success(),
        "{}",
        String::from_utf8_lossy(&probe.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&probe.stdout).unwrap();
    let packets = report["streams"][0]["nb_read_packets"]
        .as_str()
        .unwrap()
        .parse::<u64>()
        .unwrap();
    assert_eq!(
        packets, 120,
        "Un fallo HTTP transitorio no debe descartar un segmento de vídeo"
    );
    assert!(attempts.load(Ordering::SeqCst) >= if truncate_segment { 2 } else { 6 });
    assert!(playlist_attempts.load(Ordering::SeqCst) >= 2);
    let mut hashes = Vec::new();
    for input in [&source, &destination] {
        let decoded = tokio::process::Command::new("ffmpeg")
            .args(["-v", "error", "-xerror", "-i"])
            .arg(input)
            .args(["-map", "0:v:0", "-f", "framemd5", "-"])
            .output()
            .await
            .unwrap();
        assert!(
            decoded.status.success(),
            "{}",
            String::from_utf8_lossy(&decoded.stderr)
        );
        let frames: Vec<String> = String::from_utf8_lossy(&decoded.stdout)
            .lines()
            .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
            .map(|line| line.rsplit(',').next().unwrap().trim().to_string())
            .collect();
        assert_eq!(frames.len(), 120);
        hashes.push(frames);
    }
    assert!(
        hashes[0] == hashes[1],
        "La recuperación debe conservar los píxeles decodificados de todos los cuadros"
    );
    tokio::fs::remove_dir_all(root).await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn legacy_ffmpeg_falls_back_only_before_any_recording_bytes_exist() {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().join(format!(
        "cbrec_legacy_ffmpeg_{}_{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap()
    ));
    tokio::fs::create_dir_all(&root).await.unwrap();
    let executable = root.join("ffmpeg");
    tokio::fs::write(
        &executable,
        r#"#!/bin/sh
for arg do
    if [ "$arg" = "-seg_max_retry" ]; then
        echo "Unrecognized option 'seg_max_retry'" >&2
        exit 1
    fi
    output="$arg"
done
printf 'fallback recording' > "$output"
"#,
    )
    .await
    .unwrap();
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    let output = root.join("recording.mp4");
    run_ffmpeg(
        &executable,
        "https://example.com/live.m3u8",
        &output,
        None,
        0,
        None,
    )
    .await
    .unwrap();
    assert_eq!(
        tokio::fs::read(&output).await.unwrap(),
        b"fallback recording"
    );
    tokio::fs::write(&output, b"existing bytes must survive")
        .await
        .unwrap();
    assert!(run_ffmpeg(
        &executable,
        "https://example.com/live.m3u8",
        &output,
        None,
        0,
        None
    )
    .await
    .is_err());
    assert_eq!(
        tokio::fs::read(&output).await.unwrap(),
        b"existing bytes must survive"
    );
    tokio::fs::remove_dir_all(root).await.unwrap();
}

#[test]
fn http_recovery_limits_transient_statuses_and_preserves_normal_eof() {
    for source in ["local.mp4", "file:///tmp/local.mp4", "pipe:0"] {
        assert!(input_recovery_args(source, true).is_empty());
    }
    let options = input_recovery_args("https://example.com/live.m3u8", true);
    let get = |key| {
        options
            .as_chunks::<2>()
            .0
            .iter()
            .find(|p| p[0] == key)
            .map(|p| p[1])
    };
    assert_eq!(get("-reconnect_on_http_error"), Some("429,500,502,503,504"));
    assert_eq!(get("-reconnect_delay_max"), Some("5"));
    assert!(
        !input_recovery_args("https://example.com/live.m3u8", false).contains(&"-seg_max_retry")
    );
    assert_eq!(get("-rw_timeout"), Some("15000000"));
    assert_eq!(get("-seg_max_retry"), Some("3"));
    assert_eq!(get("-reconnect_at_eof"), None);
}

#[test]
fn fragmentation_only_applies_to_mp4_containers() {
    for extension in ["mp4", "MP4", "mov", "m4v"] {
        assert!(!recording_format_args(Path::new(&format!("video.{extension}"))).is_empty());
    }
    for extension in ["mkv", "ts", "mp3"] {
        assert!(recording_format_args(Path::new(&format!("video.{extension}"))).is_empty());
    }
}

#[test]
fn duration_arguments_include_ffmpeg_limit() {
    assert_eq!(
        duration_args(Some(20)),
        vec!["-t".to_string(), "20".to_string()]
    );
    assert!(duration_args(None).is_empty());
}

#[test]
fn empty_stderr_has_no_summary() {
    assert_eq!(summarize_stderr(b"\n  \n"), None);
}

#[test]
fn stderr_summary_redacts_cookie() {
    let summary = summarize_stderr(b"Cookie: PHPSESSID=secret; other=value\nfailure").unwrap();

    assert_eq!(summary, "failure | Cookie: [redacted]");
}

#[test]
fn stderr_summary_limits_lines() {
    let stderr = b"1\n2\n3\n4\n5\n6\n7\n8\n9\n";
    let summary = summarize_stderr(stderr).unwrap();

    assert_eq!(summary, "9 | 8 | 7 | 6 | 5 | 4 | 3 | 2");
}

#[test]
fn stderr_summary_truncates_only_above_character_limit() {
    let exact_limit = "a".repeat(1200);
    let above_limit = "b".repeat(1201);

    assert_eq!(summarize_stderr(exact_limit.as_bytes()), Some(exact_limit));
    let truncated = summarize_stderr(above_limit.as_bytes()).unwrap();
    assert_eq!(truncated.chars().count(), 1203);
    assert!(truncated.ends_with("..."));
}

#[tokio::test]
async fn stderr_reader_drains_input_and_keeps_the_final_failure() {
    let mut input = vec![b'x'; MAX_FFMPEG_STDERR_BYTES * 3];
    input.extend_from_slice(b"\nfatal: connection lost at the end\n");
    let (mut writer, mut reader) = tokio::io::duplex(1024);
    let writer_task = tokio::spawn(async move {
        writer.write_all(&input).await.expect("write stderr data");
    });

    let captured = read_bounded_stderr(&mut reader, &AtomicBool::new(false)).await;
    writer_task.await.expect("stderr writer completes");

    assert_eq!(captured.len(), MAX_FFMPEG_STDERR_BYTES);
    assert!(captured.ends_with(b"fatal: connection lost at the end\n"));
    assert!(summarize_stderr(&captured)
        .unwrap()
        .starts_with("fatal: connection lost at the end"));
}

#[tokio::test]
async fn damaged_input_is_remembered_after_the_warning_leaves_the_log_tail() {
    let (mut writer, mut reader) = tokio::io::duplex(8);
    let writer = tokio::spawn(async move {
        writer.write_all(b"Packet corrupt\n").await.unwrap();
        writer
            .write_all(&vec![b'x'; MAX_FFMPEG_STDERR_BYTES * 2])
            .await
            .unwrap();
    });
    let damaged = AtomicBool::new(false);
    let captured = read_bounded_stderr(&mut reader, &damaged).await;
    writer.await.unwrap();
    assert_eq!(captured.len(), MAX_FFMPEG_STDERR_BYTES);
    assert!(captured.iter().all(|byte| *byte == b'x'));
    assert!(ensure_input_integrity(&damaged).is_err());
    assert!(ensure_input_integrity(&AtomicBool::new(false)).is_ok());
}

#[tokio::test]
async fn stalled_file_is_detected() {
    let path = std::env::temp_dir().join(format!(
        "cbrec_stall_{}.part.mp4",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default()
    ));
    tokio::fs::write(&path, b"data")
        .await
        .expect("create partial file");

    tokio::time::timeout(
        Duration::from_millis(100),
        wait_for_stall(&path, Duration::from_millis(20), Duration::from_millis(5)),
    )
    .await
    .expect("stalled file must be detected within the test deadline");

    let _ = tokio::fs::remove_file(path).await;
}

#[test]
fn file_growth_resets_stall_deadline() {
    let started = Instant::now();
    let timeout = Duration::from_millis(40);
    let mut last_size = 4;
    let mut last_change = started;

    assert!(!file_has_stalled(
        &mut last_size,
        &mut last_change,
        9,
        started + Duration::from_millis(25),
        timeout,
    ));
    assert!(!file_has_stalled(
        &mut last_size,
        &mut last_change,
        9,
        started + Duration::from_millis(64),
        timeout,
    ));
    assert!(file_has_stalled(
        &mut last_size,
        &mut last_change,
        9,
        started + Duration::from_millis(65),
        timeout,
    ));
}

#[tokio::test]
async fn file_size_distinguishes_existing_and_missing_files() {
    let path = std::env::temp_dir().join(format!(
        "cbrec_size_{}.part.mp4",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default()
    ));

    assert_eq!(file_size(&path).await, 0);
    tokio::fs::write(&path, b"1234")
        .await
        .expect("create sized file");
    assert_eq!(file_size(&path).await, 4);

    let _ = tokio::fs::remove_file(path).await;
}

#[cfg(unix)]
#[tokio::test]
async fn stdin_shutdown_sends_ffmpeg_quit_command() {
    let mut command = tokio::process::Command::new("sh");
    command.args(["-c", "read line; [ \"$line\" = q ]"]);
    command.kill_on_drop(true).stdin(Stdio::piped());
    let mut child = command.spawn().expect("start test process");

    assert!(request_stdin_shutdown(child.stdin.take()).await);
    let status = tokio::time::timeout(Duration::from_millis(500), child.wait())
        .await
        .expect("process must receive stdin command")
        .expect("wait for test process");
    assert!(status.success());
}

#[cfg(unix)]
#[tokio::test]
async fn process_isolation_creates_a_process_group() {
    let mut command = tokio::process::Command::new("sh");
    command.args(["-c", "read line"]);
    command.kill_on_drop(true).stdin(Stdio::piped());
    configure_process_isolation(&mut command);
    let mut child = command.spawn().expect("start isolated process");
    let pid = rustix::process::Pid::from_raw(child.id().expect("child process id") as i32)
        .expect("valid pid");

    assert_eq!(
        rustix::process::getpgid(Some(pid)).expect("process group"),
        pid
    );

    let _ = child.kill().await;
    let _ = child.wait().await;
}

#[cfg(unix)]
#[tokio::test]
async fn process_shutdown_interrupts_the_child() {
    let mut command = tokio::process::Command::new("sleep");
    command.arg("30");
    command.kill_on_drop(true);
    let mut child = command.spawn().expect("start test process");

    request_process_shutdown(&mut child);
    tokio::time::timeout(Duration::from_secs(5), child.wait())
        .await
        .expect("interrupt must stop the process")
        .expect("wait for interrupted process");
}

#[cfg(unix)]
#[tokio::test]
async fn cancellation_waits_for_the_child_to_exit() {
    let marker = std::env::temp_dir().join(format!(
        "cbrec_shutdown_{}.txt",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default()
    ));
    let body = format!(
            "trap 'printf signal > \"{}\"; exit 1' INT\nread line\nsleep 0.1\nprintf \"$line\" > \"{}\"",
            marker.display(),
            marker.display()
        );
    let mut command = tokio::process::Command::new("sh");
    command.args(["-c", &body]);
    command.kill_on_drop(true).stdin(Stdio::piped());
    let mut child = command.spawn().expect("start test process");

    let stdin = child.stdin.take();
    cancel_ffmpeg(&mut child, stdin, None).await;

    assert!(child.try_wait().expect("inspect child status").is_some());
    assert_eq!(
        tokio::fs::read_to_string(&marker)
            .await
            .expect("read shutdown marker"),
        "q"
    );
    let _ = tokio::fs::remove_file(marker).await;
}

#[cfg(unix)]
#[tokio::test]
async fn successful_process_returns_ok() {
    let output = std::env::temp_dir().join("cbrec_success.mp4");

    let result = run_ffmpeg(
        Path::new("true"),
        "https://example.com/live.m3u8",
        &output,
        None,
        0,
        None,
    )
    .await;

    assert!(result.is_ok());
}

#[cfg(unix)]
#[tokio::test]
async fn failed_process_reports_nonzero_exit() {
    let output = std::env::temp_dir().join("cbrec_failure.mp4");

    let error = run_ffmpeg(
        Path::new("false"),
        "https://example.com/live.m3u8",
        &output,
        None,
        0,
        None,
    )
    .await
    .expect_err("non-zero process must fail")
    .to_string();

    assert!(error.contains("FFmpeg exited with status"));
}

#[cfg(unix)]
#[tokio::test]
async fn pre_cancelled_process_returns_cancelled() {
    let executable = std::env::temp_dir().join("cbrec_missing_ffmpeg_executable");
    let output = executable.with_extension("mp4");
    let (cancel_tx, cancel_rx) = watch::channel(true);

    let result = run_ffmpeg(
        &executable,
        "https://example.com/live.m3u8",
        &output,
        None,
        0,
        Some(cancel_rx),
    )
    .await;

    assert!(matches!(
        result,
        Err(InfrastructureError::RecordingCancelled)
    ));
    drop(cancel_tx);
}

#[tokio::test]
async fn missing_executable_reports_start_failure() {
    let executable = std::env::temp_dir().join("cbrec_missing_ffmpeg_executable");
    let output = executable.with_extension("mp4");

    let error = run_ffmpeg(
        &executable,
        "https://example.com/live.m3u8",
        &output,
        None,
        0,
        None,
    )
    .await
    .expect_err("missing executable must fail")
    .to_string();

    assert!(error.contains("Failed to start ffmpeg"));
}

#[tokio::test]
async fn insufficient_disk_space_prevents_process_start() {
    let executable = std::env::temp_dir().join("cbrec_missing_ffmpeg_executable");
    let output = executable.with_extension("mp4");

    let error = run_ffmpeg(
        &executable,
        "https://example.com/live.m3u8",
        &output,
        None,
        u64::MAX,
        None,
    )
    .await
    .expect_err("low disk must fail before process start")
    .to_string();

    assert!(error.contains("espacio insuficiente"));
    assert!(!error.contains("Failed to start ffmpeg"));
}

#[cfg(unix)]
async fn ffmpeg_que_espera() -> (std::path::PathBuf, std::path::PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().join(format!(
        "cbrec_ffmpeg_espera_{}_{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap()
    ));
    tokio::fs::create_dir_all(&root).await.unwrap();
    let executable = root.join("ffmpeg");
    tokio::fs::write(&executable, "#!/bin/sh\n# Como FFmpeg: anota cómo lo llamaron y graba hasta recibir q por stdin.\nprintf '%s\\n' \"$@\" \"MALLOC_ARENA_MAX=$MALLOC_ARENA_MAX\" > \"$(dirname \"$0\")/argumentos\"\nread orden\n[ \"$orden\" = q ]\n")
        .await
        .unwrap();
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    (root, executable)
}

#[cfg(unix)]
#[tokio::test]
async fn cancelar_o_agotar_la_duracion_detiene_una_grabacion_en_curso() {
    let (root, executable) = ffmpeg_que_espera().await;
    let output = root.join("grabacion.mp4");

    let (cancel_tx, cancel_rx) = watch::channel(false);
    let cancelar = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        cancel_tx.send(true).unwrap();
    });
    let inicio = Instant::now();
    let result = run_ffmpeg(
        &executable,
        "https://example.com/live.m3u8",
        &output,
        None,
        0,
        Some(cancel_rx),
    )
    .await;
    assert!(matches!(
        result,
        Err(InfrastructureError::RecordingCancelled)
    ));
    assert!(inicio.elapsed() < Duration::from_secs(SHUTDOWN_GRACE_SECS));
    cancelar.await.unwrap();
    let argumentos = tokio::fs::read_to_string(root.join("argumentos"))
        .await
        .unwrap();
    let sondeo = argumentos.find("-probesize\n1000000\n-analyzeduration\n1000000\n");
    assert!(sondeo.is_some_and(|posicion| posicion < argumentos.find("-i\n").unwrap()));
    assert!(argumentos.ends_with("MALLOC_ARENA_MAX=1\n"));

    // Este falso ignora -t: comprueba la red de seguridad que corta 10 s después del límite.
    let result = run_ffmpeg(
        &executable,
        "https://example.com/live.m3u8",
        &output,
        Some(1),
        0,
        None,
    )
    .await;
    assert!(matches!(
        result,
        Err(InfrastructureError::RecordingCancelled)
    ));

    tokio::fs::remove_dir_all(root).await.unwrap();
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn el_bloqueo_de_suspension_se_suelta_al_terminar_la_grabacion() {
    async fn bloqueos_de(pid: u32) -> usize {
        let listado = tokio::process::Command::new("systemd-inhibit")
            .args(["--list", "--no-pager"])
            .output()
            .await
            .map(|salida| String::from_utf8_lossy(&salida.stdout).into_owned())
            .unwrap_or_default();
        listado
            .lines()
            .filter(|linea| {
                linea.starts_with("cbrec ")
                    && linea
                        .split_whitespace()
                        .any(|campo| campo == pid.to_string())
            })
            .count()
    }
    let Some(bloqueo) = impedir_suspension_automatica() else {
        return; // Sin systemd-inhibit no hay bloqueo que soltar.
    };
    let pid = bloqueo.id().unwrap();
    let limite = Instant::now() + Duration::from_secs(2);
    while bloqueos_de(pid).await == 0 {
        if Instant::now() > limite {
            return; // Sin logind (contenedores, CI) systemd-inhibit sale sin registrar nada.
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    drop(bloqueo);
    let limite = Instant::now() + Duration::from_secs(2);
    while bloqueos_de(pid).await > 0 {
        assert!(
            Instant::now() < limite,
            "el bloqueo debe soltarse al terminar"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
