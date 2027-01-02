# Transque App developer skills

The `transque-app` plugin provides four skills for contributors to `GeorgeXie2333/transque-app`.
Open the application checkout when using a skill. Repository paths in the instructions refer to that checkout.

## Install

Register the marketplace from the `dev` branch, then install `transque-app@transque-app`.

### Codex

```shell
codex plugin marketplace add GeorgeXie2333/transque-app --ref dev
codex plugin add transque-app@transque-app
```

### Claude Code

```shell
claude plugin marketplace add 'GeorgeXie2333/transque-app#dev'
claude plugin install transque-app@transque-app
```

To test a pull request before it reaches `dev`, open its checkout in a fresh CLI configuration.
Run `codex plugin marketplace add ./` or `claude plugin marketplace add ./` from the repository
root, then use the corresponding install command above.

## Skills

- [transque-app-dev-loop](skills/transque-app-dev-loop/SKILL.md) runs Linux/WSL checks and previews the UI with the fake engine.
- [transque-app-quality-gates](skills/transque-app-quality-gates/SKILL.md) selects the checks required for a particular diff.
- [transque-app-privileged-safety](skills/transque-app-privileged-safety/SKILL.md) identifies workstation-safe checks and the environments needed for live operations.
- [transque-app-platform-packaging](skills/transque-app-platform-packaging/SKILL.md) locates the platform build and package verification procedures.
