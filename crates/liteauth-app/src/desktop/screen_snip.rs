/// Captures only the selected region. Screenshot tools stream PNG bytes through a pipe,
/// leaving the user's clipboard and filesystem untouched.
#[cfg(target_os = "linux")]
pub(crate) fn capture_linux_region(
    wayland: bool,
) -> Result<Option<zeroize::Zeroizing<Vec<u8>>>, &'static str> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use zeroize::Zeroizing;

    let mut command = if wayland {
        let selection = Command::new("slurp")
            .output()
            .map_err(|_| "当前 Wayland 截屏需要 slurp 和 grim，也可用系统截图后按 Ctrl+V 添加")?;
        if !selection.status.success() || selection.stdout.is_empty() {
            return Ok(None);
        }
        let geometry = std::str::from_utf8(&selection.stdout)
            .map_err(|_| "无法读取截屏选区")?
            .trim();
        let mut command = Command::new("grim");
        command.args(["-g", geometry, "-"]);
        command
    } else {
        let mut command = Command::new("import");
        command.arg("png:-");
        command
    };
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| {
            if wayland {
                "无法启动 grim，请用系统截图后按 Ctrl+V 添加"
            } else {
                "X11 截屏需要 ImageMagick 的 import 工具，也可用系统截图后按 Ctrl+V 添加"
            }
        })?;
    let mut png = Zeroizing::new(Vec::new());
    let max = super::file_dialog::MAX_QR_FILE_BYTES;
    let read = child
        .stdout
        .take()
        .expect("piped stdout")
        .take(max + 1)
        .read_to_end(&mut png);
    let oversized = png.len() as u64 > max;
    if read.is_err() || oversized {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|_| "截屏工具运行失败")?;
    if oversized {
        return Err("截图超过 20 MiB，请缩小选区后重试");
    }
    read.map_err(|_| "无法读取截图")?;
    if !status.success() || png.is_empty() {
        return if wayland {
            Err("无法截取当前屏幕，请用系统截图后按 Ctrl+V 添加")
        } else {
            Ok(None)
        };
    }
    Ok(Some(png))
}
