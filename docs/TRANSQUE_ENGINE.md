# Transque engine and service

Transque is a fork of the upstream Usque engine (see LICENSE.md for the
original copyright and license, which are preserved). On the transque branch
every runtime identity is Transque, so it coexists with a stock Usque install
without touching it:

- Binaries: `transque-engine`, `transque-agent`,
  `transque-agent-maintenance`, `transque-update`, `transque-uninstall`
  (`.exe` on Windows). Cargo packages and crate directories are
  `transque-*`; the protobuf package is `transque.v1`.
- macOS launchd label: `com.klawu.transque.agent`; install directory
  `/Library/PrivilegedHelperTools/com.klawu.transque.agent/` (agent, pinned
  engine, `install.json`, `control.sock`); LaunchDaemon
  `/Library/LaunchDaemons/com.klawu.transque.agent.plist`; state
  `/Library/Application Support/Transque/Agent/`; PF anchor prefix
  `com.apple/zzzz.transque.<session>`; clean-uninstall proof
  `transque-clean-uninstall-v1`.
- Linux: `transque-agent.service`, `/usr/lib/transque/`, `/run/transque/`,
  `/etc/transque/`, `/var/lib/transque/`.
- Windows: service `TransqueAgent` ("Transque Agent"), pipe
  `\\.\pipe\net.klawu.transque.agent.v1`.
- App identity: `net.klawu.transque` (Android applicationId/JNI, macOS bundle
  and NetworkExtension identifiers, Linux desktop/policy files).
- Environment variables use the `TRANSQUE_` prefix; config, state, log and
  cache paths use Transque names.

Stock Usque (`com.usque.agent` on macOS, `usque-agent.service` on Linux,
`UsqueAgent` on Windows, and its install/state directories, sockets and
plists) is never read, stopped, replaced or removed by Transque maintenance.
Both can be installed at once; only one should own TUN routes, DNS and system
proxy at a time, so connect with one client at a time.

Migration: there is no in-place migration from a fork build that previously
replaced the stock service, and no shared config/state with stock Usque.
Installing Transque creates its own identity beside whatever already exists.
Rollback of a Transque install/repair only ever restores the previous
Transque service identity, using the same atomic next/previous replacement
and journal as before, scoped to the Transque paths above.
