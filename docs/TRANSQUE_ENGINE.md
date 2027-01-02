# Transque engine and service

On the transque branch the engine binary is transque-engine
(transque-engine.exe on Windows), renamed from upstream usque-engine. The
Cargo package is also transque-engine. The crate directory keeps the upstream
usque-engine name to limit merge churn.

## Separate Transque service (macOS)

Transque owns a privileged service that is fully separate from stock Usque:

- Agent binary: `transque-agent`; maintenance helper:
  `transque-agent-maintenance`. The Cargo package and library keep the
  upstream `usque-agent` / `usque_agent` names; only the produced binary is
  renamed via `[[bin]]`.
- launchd label: `com.klawu.transque.agent`
- Install directory: `/Library/PrivilegedHelperTools/com.klawu.transque.agent/`
  (agent, pinned `transque-engine`, `install.json`, `control.sock`)
- LaunchDaemon: `/Library/LaunchDaemons/com.klawu.transque.agent.plist`
- State directory: `/Library/Application Support/Transque/Agent/`
  (network journal, resources, system-proxy and maintenance records, locks)
- PF anchor prefix: `com.apple/zzzz.transque.<session>`
- Clean-uninstall proof: `com.klawu.transque.agent.clean-uninstall` containing
  `transque-clean-uninstall-v1`

Stock Usque (`com.usque.agent`, its install/state directories, socket and
plist) is never read, stopped, replaced or removed by Transque maintenance.
Both services can be installed at once; only one should own TUN routes, DNS
and system proxy at a time, so connect with one client at a time.

Migration: there is no in-place migration from a fork build that previously
replaced the stock service. Installing the Transque service creates the new
identity beside whatever already exists; the old `com.usque.agent` install is
left untouched for stock Usque (or manual removal with its own maintenance
tool). Rollback of a Transque install/repair only ever restores the previous
Transque service identity, using the same atomic next/previous replacement
and journal as before, scoped to the Transque paths above.
