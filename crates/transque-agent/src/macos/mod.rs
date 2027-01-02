//! Darwin privilege boundary. Never reuse Windows/Linux resource identities.
//! Production availability remains gated on externally observed acceptance.

pub use transque_platform::darwin_packet as packet;
pub mod auth;
pub mod backend;
pub mod boot;
pub mod command;
pub mod dns;
pub mod firewall;
pub mod journal;
pub mod network;
pub mod pf_reference;
pub mod resources;
pub mod routes;
pub mod server;
pub mod socket;
mod system_proxy;
pub mod transaction;
pub mod utun;

pub const SERVICE_LABEL: &str = "com.klawu.transque.agent";
pub const INSTALL_DIRECTORY: &str = "/Library/PrivilegedHelperTools/com.klawu.transque.agent";
pub const STATE_DIRECTORY: &str = "/Library/Application Support/Transque/Agent";
pub const SOCKET_PATH: &str =
    "/Library/PrivilegedHelperTools/com.klawu.transque.agent/control.sock";
pub const ENGINE_PATH: &str =
    "/Library/PrivilegedHelperTools/com.klawu.transque.agent/transque-engine";
pub const JOURNAL_PATH: &str = "/Library/Application Support/Transque/Agent/network.json";
pub const INSTALL_RECORD_PATH: &str =
    "/Library/PrivilegedHelperTools/com.klawu.transque.agent/install.json";
pub const RESOURCE_PATH: &str = "/Library/Application Support/Transque/Agent/resources.json";
pub const MACOS_PROTOCOL_VERSION: u32 = 1;
// Approved for v0.4.0+ after external acceptance on both arm64 and x86_64.
// No environment variable, GUI preference or install manifest can override it.
pub const RELEASE_APPROVED: bool = true;

/// Also recorded in each signed Mach-O so cross-built packages can verify
/// both helpers without executing them or relying on a mutable bundle plist.
#[used]
// SAFETY: this dedicated read-only Mach-O section contains one boolean byte.
#[unsafe(link_section = "__TEXT,__transque_tun")]
pub static TEST_TUN_ENABLED: bool = cfg!(feature = "macos-test-tun");

#[cfg(test)]
mod identity_tests {
    use super::*;

    #[test]
    fn transque_service_identity_is_separate_from_stock_usque() {
        assert_eq!(SERVICE_LABEL, "com.klawu.transque.agent");
        assert_eq!(
            INSTALL_DIRECTORY,
            "/Library/PrivilegedHelperTools/com.klawu.transque.agent"
        );
        assert_eq!(
            SOCKET_PATH,
            concat!(
                "/Library/PrivilegedHelperTools/com.klawu.transque.agent/",
                "control.sock"
            )
        );
        assert!(ENGINE_PATH.ends_with("/transque-engine"));
        assert_eq!(
            STATE_DIRECTORY,
            "/Library/Application Support/Transque/Agent"
        );
        for path in [
            INSTALL_DIRECTORY,
            SOCKET_PATH,
            ENGINE_PATH,
            STATE_DIRECTORY,
            JOURNAL_PATH,
            RESOURCE_PATH,
        ] {
            assert!(!path.contains("com.usque"), "{path}");
            assert!(!path.contains("/Usque/"), "{path}");
        }
        assert!(SOCKET_PATH.len() <= 100);
    }
}
