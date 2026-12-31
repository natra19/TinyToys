//! The scrolling test window of SC-E05 to SC-E07, in a process of its own (the capture refuses
//! windows of the app and these tests own nothing else): a sticky header over a page whose every
//! pixel row can be told apart.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use e2e::{Desk, wait_until};
use tt_win::focus::Target;
use tt_win::monitors::displays;
use tt_win::test_support::{ChildProcess, move_mouse};
use tt_win::window_style::{Point, cursor_position};

pub const WIDTH: i32 = 320;
pub const HEADER: i32 = 40;
pub const VIEW: i32 = 400;
pub const DOCUMENT: i32 = 1600;
pub const HEADER_COLOUR: (u8, u8, u8) = (30, 60, 90);
/// How long [`Page::hang`] stops the page; the script sleeps this long.
pub const HANG: Duration = Duration::from_secs(8);

/// The colour at `x`, `y` of the whole picture: the header, then the document.
pub fn expected(x: usize, y: usize) -> (u8, u8, u8) {
    if y < HEADER as usize {
        return HEADER_COLOUR;
    }
    let (row, column) = (y - HEADER as usize, x / 40);
    (
        ((row * 37 + column * 11) % 251) as u8,
        ((row * 91 + column * 53) % 241) as u8,
        ((row * 13 + column * 97) % 239) as u8,
    )
}

const SCRIPT: &str = r#"
param([string]$Dir, [int]$X, [int]$Y, [int]$Rows)
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Name Dpi -Namespace Test -MemberDefinition '[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();'
[void][Test.Dpi]::SetProcessDPIAware()
$page = New-Object System.Drawing.Bitmap 320, $Rows
$g = [System.Drawing.Graphics]::FromImage($page)
for ($row = 0; $row -lt $Rows; $row++) {
  for ($c = 0; $c -lt 8; $c++) {
    $colour = [System.Drawing.Color]::FromArgb(($row * 37 + $c * 11) % 251, ($row * 91 + $c * 53) % 241, ($row * 13 + $c * 97) % 239)
    $brush = New-Object System.Drawing.SolidBrush $colour
    $g.FillRectangle($brush, $c * 40, $row, 40, 1)
    $brush.Dispose()
  }
}
$g.Dispose()
$form = New-Object System.Windows.Forms.Form
$form.Text = 'tt-script-window'
$form.FormBorderStyle = 'None'
$form.StartPosition = 'Manual'
$form.AutoScaleMode = 'None'
$form.Location = New-Object System.Drawing.Point $X, $Y
$form.ClientSize = New-Object System.Drawing.Size 320, 440
[System.Windows.Forms.Form].GetProperty('DoubleBuffered', [System.Reflection.BindingFlags]'Instance,NonPublic').SetValue($form, $true)
$script:offset = 0
$form.add_Paint({
  param($s, $e)
  $e.Graphics.DrawImageUnscaled($page, 0, 40 - $script:offset)
  $header = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(30, 60, 90))
  $e.Graphics.FillRectangle($header, 0, 0, 320, 40)
  $header.Dispose()
})
function Set-Offset([int]$value) {
  $script:offset = [Math]::Max(0, [Math]::Min($Rows - 400, $value))
  $form.Invalidate()
}
$script:wheels = 0
$form.add_MouseWheel({
  param($s, $e)
  $script:wheels++
  Set-Content (Join-Path $Dir 'wheels.txt') $script:wheels
  Set-Offset ($script:offset - [int]($e.Delta * 2 / 3))
})
$command = Join-Path $Dir 'offset.txt'
$timer = New-Object System.Windows.Forms.Timer
$timer.Interval = 50
$timer.add_Tick({
  if (Test-Path $command) {
    $wanted = Get-Content $command -TotalCount 1
    Remove-Item $command
    # a window that stops answering
    if ($wanted -eq 'hang') { Start-Sleep -Seconds 8 } else { Set-Offset ([int]$wanted) }
  }
})
$timer.Start()
$form.add_Shown({ Set-Content (Join-Path $Dir 'window.txt') $form.Handle.ToInt64() })
[System.Windows.Forms.Application]::Run($form)
"#;

pub struct Page {
    form: Form,
    pub window: isize,
    pub origin: Point,
}

impl Page {
    /// Bottom left of the primary monitor, so that the panel goes to its right.
    #[track_caller]
    pub fn open() -> Self {
        Self::open_with(DOCUMENT)
    }

    /// A page of `rows` rows under the header.
    #[track_caller]
    pub fn open_with(rows: i32) -> Self {
        let monitors = displays().expect("monitors");
        let primary = monitors.iter().find(|d| d.primary).expect("a primary");
        let work = primary.monitor.work;
        let origin = Point {
            x: work.x + 20,
            y: work.y + work.height - HEADER - VIEW - 20,
        };
        let form = Form::open(SCRIPT, origin, &["-Rows", &rows.to_string()]);
        Self {
            window: form.window,
            form,
            origin,
        }
    }

    /// How many wheel turns have reached the window.
    pub fn wheels(&self) -> u32 {
        self.form.wheels()
    }

    /// Stops answering for a few seconds, as a hung program does.
    pub fn hang(&self) {
        self.form.command("hang");
    }

    pub fn at(&self, x: i32, y: i32) -> Point {
        Point {
            x: self.origin.x + x,
            y: self.origin.y + y,
        }
    }

    pub fn target(&self) -> Target {
        Target::from_window(self.window).expect("the test window")
    }

    #[track_caller]
    pub fn front(&self, desk: &Desk) {
        let target = self.target();
        wait_until("the scrolling window in front", || {
            if target.activate() {
                return true;
            }
            if let Ok(here) = cursor_position() {
                let _ = move_mouse(&desk.session, here);
            }
            target.activate()
        });
    }

    /// Moves the page without any input, like a jump the capture did not see coming.
    pub fn jump(&self, offset: i32) {
        self.form.command(&offset.to_string());
    }
}

const COVER: &str = r#"
param([string]$Dir, [int]$X, [int]$Y)
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Name Dpi -Namespace Test -MemberDefinition '[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();'
[void][Test.Dpi]::SetProcessDPIAware()
# shown on top without taking the keyboard: TOPMOST, TOOLWINDOW and NOACTIVATE
Add-Type -ReferencedAssemblies System.Windows.Forms, System.Drawing -TypeDefinition @'
public class TestCover : System.Windows.Forms.Form {
  protected override bool ShowWithoutActivation { get { return true; } }
  protected override System.Windows.Forms.CreateParams CreateParams {
    get { var p = base.CreateParams; p.ExStyle |= 0x08000088; return p; }
  }
}
'@
$form = New-Object TestCover
$form.Text = 'tt-script-window'
$form.FormBorderStyle = 'None'
$form.StartPosition = 'Manual'
$form.AutoScaleMode = 'None'
$form.Location = New-Object System.Drawing.Point $X, $Y
$form.ClientSize = New-Object System.Drawing.Size 120, 80
$script:wheels = 0
$form.add_MouseWheel({
  $script:wheels++
  Set-Content (Join-Path $Dir 'wheels.txt') $script:wheels
})
$form.add_Shown({ Set-Content (Join-Path $Dir 'window.txt') $form.Handle.ToInt64() })
[System.Windows.Forms.Application]::Run($form)
"#;

/// A window of 120x80 put over another one, which leaves the keyboard where it is and counts
/// the wheel turns it gets.
pub struct Cover(Form);

impl Cover {
    #[track_caller]
    pub fn open(origin: Point) -> Self {
        Self(Form::open(COVER, origin, &[]))
    }

    pub fn wheels(&self) -> u32 {
        self.0.wheels()
    }
}

/// A window drawn by a PowerShell script, in a process of its own. The script is given
/// `-Dir -X -Y`, writes its handle into `window.txt` and obeys `offset.txt`.
pub struct Form {
    _process: ChildProcess,
    pub folder: tempfile::TempDir,
    pub window: isize,
}

impl Form {
    #[track_caller]
    pub fn open(script: &str, origin: Point, arguments: &[&str]) -> Self {
        let folder = tempfile::tempdir().expect("folder");
        let file: PathBuf = folder.path().join("window.ps1");
        std::fs::write(&file, script).expect("script");
        let mut command = Command::new("powershell.exe");
        command
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&file)
            .arg("-Dir")
            .arg(folder.path())
            .args(["-X", &origin.x.to_string(), "-Y", &origin.y.to_string()])
            .args(arguments);
        let process = ChildProcess::spawn(&mut command).expect("the test window's process");
        let window = read_window(folder.path());
        Self {
            _process: process,
            folder,
            window,
        }
    }

    /// The count the script keeps in `wheels.txt`.
    pub fn wheels(&self) -> u32 {
        let file = self.folder.path().join("wheels.txt");
        let read = || std::fs::read_to_string(&file).ok()?.trim().parse().ok();
        if !file.exists() {
            return 0;
        }
        // it may be caught half written
        wait_until("the wheel count", || read().is_some());
        read().unwrap_or_default()
    }

    /// Hands the script a line and waits until it has taken it.
    pub fn command(&self, line: &str) {
        let written = self.folder.path().join("offset.txt");
        std::fs::write(&written, line).expect("command");
        wait_until("the window to take the command", || !written.exists());
    }
}

#[track_caller]
fn read_window(folder: &Path) -> isize {
    let file = folder.join("window.txt");
    let read = || std::fs::read_to_string(&file).ok()?.trim().parse().ok();
    wait_until("the test window", || read().is_some());
    read().expect("just seen")
}
