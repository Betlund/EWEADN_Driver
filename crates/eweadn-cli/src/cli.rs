//! Command line interface definitions.

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};

/// EWEADN X87 键盘 Linux 驱动命令行工具
#[derive(Debug, Parser)]
#[command(
    name = "eweadn",
    version,
    about = "EWEADN X87 键盘 Linux 驱动命令行工具",
    long_about = "通过 eweadnd 守护进程读写键盘配置，或诊断设备与 udev/systemd 状态。\n\
                  示例:\n  eweadn status\n  eweadn profiles use CS模式\n  eweadn led set --mode breathing --rgb 255,80,80\n  eweadn keys set --key Caps --action keyboard:29\n  eweadn doctor --json"
)]
pub struct Cli {
    /// Unix socket path of the daemon (default: XDG runtime dir).
    #[arg(long, global = true, env = "EWEADN_SOCKET", value_name = "PATH")]
    pub socket: Option<PathBuf>,

    /// Output raw JSON instead of human readable text.
    #[arg(long, global = true)]
    pub json: bool,

    /// Disable ANSI colors.
    #[arg(long, global = true)]
    pub no_color: bool,

    /// Use a mock (no hardware) daemon, starting one when needed.
    #[arg(long, global = true)]
    pub mock: bool,

    #[command(subcommand)]
    pub command: Commands,
}

/// On/off switch parser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OnOff {
    /// On.
    On,
    /// Off.
    Off,
}

impl OnOff {
    /// Convert to bool.
    pub fn value(self) -> bool {
        matches!(self, OnOff::On)
    }
}

/// Top level commands.
#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Show driver, device and profile status.
    Status,
    /// Inspect or reset the connected keyboard.
    Device {
        #[command(subcommand)]
        command: DeviceCommand,
    },
    /// Manage configuration profiles stored on this computer.
    Profiles {
        #[command(subcommand)]
        command: ProfilesCommand,
    },
    /// Inspect or change key mappings of the active profile.
    Keys {
        #[command(subcommand)]
        command: KeysCommand,
    },
    /// Inspect or change the keyboard lighting.
    Led {
        #[command(subcommand)]
        command: LedCommand,
    },
    /// Inspect or change polling rate, debounce and sleep settings.
    Performance {
        #[command(subcommand)]
        command: PerformanceCommand,
    },
    /// Control the background daemon process.
    Daemon {
        #[command(subcommand)]
        command: DaemonCommand,
    },
    /// Manage the systemd user service (auto start at login).
    Service {
        #[command(subcommand)]
        command: ServiceCommand,
    },
    /// List candidate vendor HID interfaces from sysfs (read only).
    Discover,
    /// Run environment, permission and service diagnostics.
    Doctor,
    /// Show the HTTP API endpoints and connection information.
    Api,
    /// Stream daemon events as JSON lines (debugging).
    Subscribe,
    /// Check for or install updates from GitHub releases.
    Update {
        #[command(subcommand)]
        command: UpdateCommand,
    },
    /// Print version information.
    Version,
}

/// Update subcommands.
#[derive(Debug, Subcommand)]
pub enum UpdateCommand {
    /// Compare the installed version with the latest GitHub release.
    Check {
        /// GitHub repository in owner/name form (default: Betlund/EWEADN_Driver).
        #[arg(long)]
        repo: Option<String>,
    },
    /// Download, verify and install the latest release.
    Install {
        /// GitHub repository in owner/name form (default: Betlund/EWEADN_Driver).
        #[arg(long)]
        repo: Option<String>,
        /// Install into this directory instead of the current binary directory.
        #[arg(long, value_name = "PATH")]
        dir: Option<PathBuf>,
        /// Skip daemon restart after installing.
        #[arg(long)]
        no_restart: bool,
        /// Answer yes to the replacement confirmation.
        #[arg(long)]
        yes: bool,
    },
}

/// Device subcommands.
#[derive(Debug, Subcommand)]
pub enum DeviceCommand {
    /// Show detailed device information and current hardware state.
    Show,
    /// Re-read device information and hardware state from the keyboard.
    Refresh,
    /// Restore the firmware defaults (dangerous).
    Reset {
        /// Do not ask for confirmation.
        #[arg(long)]
        yes: bool,
    },
    /// Print the raw key table currently stored in the firmware.
    Keys,
}

/// Profile subcommands.
#[derive(Debug, Subcommand)]
pub enum ProfilesCommand {
    /// List all profiles.
    List,
    /// Show one profile as JSON.
    Show {
        /// Profile id, name or unique prefix.
        target: String,
    },
    /// Switch to a profile and write it to the keyboard.
    Use {
        /// Profile id, name or unique prefix.
        target: String,
    },
    /// Create a new profile.
    Create {
        /// Display name.
        name: String,
        /// Copy keys / lighting / performance from this profile.
        #[arg(long, value_name = "PROFILE")]
        from: Option<String>,
        /// Accent color (#RRGGBB).
        #[arg(long)]
        color: Option<String>,
        /// Description.
        #[arg(long)]
        description: Option<String>,
    },
    /// Rename or re-describe an existing profile.
    Update {
        /// Profile id, name or unique prefix.
        target: String,
        /// New display name.
        #[arg(long)]
        name: Option<String>,
        /// New description.
        #[arg(long)]
        description: Option<String>,
        /// New accent color.
        #[arg(long)]
        color: Option<String>,
    },
    /// Delete a profile.
    Delete {
        /// Profile id, name or unique prefix.
        target: String,
        /// Do not ask for confirmation.
        #[arg(long)]
        yes: bool,
    },
    /// Export a profile as JSON.
    Export {
        /// Profile id, name or unique prefix.
        target: String,
        /// Write to a file instead of stdout.
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// Import a profile from a JSON file ("-" reads stdin).
    Import {
        /// File path or "-" for stdin.
        file: String,
    },
}

/// Key mapping subcommands.
#[derive(Debug, Subcommand)]
pub enum KeysCommand {
    /// Show key overrides of the active profile (or the firmware table).
    Show {
        /// Show the table currently stored in the firmware instead of the profile.
        #[arg(long)]
        device: bool,
    },
    /// Assign an action to one physical key of the active profile.
    Set {
        /// Physical key name (A, Esc, LShift, Up, ...).
        #[arg(long)]
        key: String,
        /// Action spec: keyboard:USAGE, consumer:VALUE, mouse:P1:P2, func:VALUE, socd:MODE[:PEER_KEY],
        /// or disabled/none to suppress the key.
        /// Specify socd:MODE:PEER_KEY (e.g. --key A --action socd:4:D) to pair two keys at once,
        /// or set socd:MODE on two opposite keys sequentially.
        #[arg(long)]
        action: String,
        /// Save the profile but do not write it to the keyboard.
        #[arg(long)]
        no_apply: bool,
    },
    /// Restore one key or all keys of the active profile to the factory default.
    Reset {
        /// Physical key name; omit with --all.
        #[arg(long)]
        key: Option<String>,
        /// Reset every key.
        #[arg(long)]
        all: bool,
        /// Save the profile but do not write it to the keyboard.
        #[arg(long)]
        no_apply: bool,
    },
}

/// Lighting subcommands.
#[derive(Debug, Subcommand)]
pub enum LedCommand {
    /// Read the current lighting configuration.
    Get,
    /// Turn the LEDs off (external override; the active profile is untouched).
    Off,
    /// Restore the active profile's lighting.
    On,
    /// Apply a lighting configuration to the keyboard.
    Set {
        /// Lighting mode by name (breathing, wave, ...), number or 0xHEX.
        #[arg(long)]
        mode: Option<String>,
        /// Primary color as R,G,B.
        #[arg(long, value_name = "R,G,B")]
        rgb: Option<String>,
        /// Secondary color as R,G,B.
        #[arg(long, value_name = "R,G,B")]
        secondary_rgb: Option<String>,
        /// Brightness level 1..5.
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..=5))]
        brightness: Option<u8>,
        /// Animation speed level 1..5.
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..=5))]
        speed: Option<u8>,
        /// Color mode: 0 = single color, 1 = rainbow.
        #[arg(long, value_parser = clap::value_parser!(u8).range(0..=1))]
        color_mode: Option<u8>,
        /// Reversed animation direction.
        #[arg(long)]
        backward: bool,
        /// Forward animation direction.
        #[arg(long, conflicts_with = "backward")]
        forward: bool,
        /// Also store the effect in the active profile.
        #[arg(long)]
        save: bool,
    },
}

/// Performance subcommands.
#[derive(Debug, Subcommand)]
pub enum PerformanceCommand {
    /// Read the current performance configuration.
    Get,
    /// Apply performance settings to the keyboard.
    Set {
        /// Polling rate in Hz: 125 / 250 / 500 / 1000.
        #[arg(long, value_name = "HZ")]
        report_rate: Option<u16>,
        /// Wireless sleep timeout in minutes (0 = never).
        #[arg(long, value_parser = clap::value_parser!(u8).range(0..=30))]
        sleep: Option<u8>,
        /// Debounce level 1..5.
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..=5))]
        debounce: Option<u8>,
        /// Windows key lock.
        #[arg(long, value_enum)]
        win_lock: Option<OnOff>,
        /// System mode: win or mac.
        #[arg(long, value_name = "win|mac")]
        system: Option<String>,
        /// Also store the settings in the active profile.
        #[arg(long)]
        save: bool,
    },
}

/// Daemon subcommands.
#[derive(Debug, Subcommand)]
pub enum DaemonCommand {
    /// Show whether the daemon is running and its socket.
    Status,
    /// Start the daemon (as a background process or via systemd).
    Start,
    /// Stop the daemon.
    Stop,
    /// Restart the daemon.
    Restart,
    /// Stop every eweadnd instance and remove a stale socket (fixes duplicate
    /// daemons that keep the keyboard device locked).
    Clean,
    /// Print the last lines of the daemon log.
    Log {
        /// Number of lines to print.
        #[arg(long, default_value_t = 80)]
        lines: usize,
    },
}

/// systemd user service subcommands.
#[derive(Debug, Subcommand)]
pub enum ServiceCommand {
    /// Show the service and auto-start status.
    Status,
    /// Enable the service at login.
    Enable,
    /// Disable auto-start.
    Disable,
    /// Start the service now.
    Start,
    /// Stop the service now.
    Stop,
    /// Restart the service.
    Restart,
}
