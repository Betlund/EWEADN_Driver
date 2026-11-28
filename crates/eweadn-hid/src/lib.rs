//! Linux hidraw access for the EWEADN X87 vendor configuration interface.
//!
//! * [`discovery`] scans sysfs for the hidden vendor HID interface
//!   (usage page `0xFF68`, usage `0x61`) without opening the device.
//! * [`hidraw`] provides the real transport: non-blocking reads with `poll(2)`,
//!   report-id prefix handling and exclusive advisory locking.
//! * [`session`] implements the request/response protocol on top of a
//!   [`transport::HidBackend`], including fragmentation, retries and
//!   asynchronous notification filtering.
//! * [`mock`] emulates the firmware for tests, the CLI `--mock` mode and the GUI
//!   demo mode.
//!
//! No third-party HID library is used: the driver talks to `/dev/hidraw*`
//! directly so it has no udev/libudev dependency.

pub mod discovery;
pub mod error;
pub mod hidraw;
pub mod mock;
pub mod session;
pub mod transport;

pub use discovery::{discover, discover_in, DiscoveredDevice, TransportKind};
pub use error::HidError;
pub use hidraw::HidrawDevice;
pub use mock::MockDevice;
pub use session::{Session, TransferStats};
pub use transport::{BackendKind, HidBackend};

/// Default read timeout for a single response report.
pub const DEFAULT_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(800);
/// Default number of retries when a response does not arrive.
pub const DEFAULT_RETRIES: u32 = 2;
