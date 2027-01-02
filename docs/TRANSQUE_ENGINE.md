# Transque engine rename

On the transque branch the engine binary is transque-engine (transque-engine.exe on Windows), renamed from upstream usque-engine. The Cargo package is also transque-engine. The crate directory keeps the upstream usque-engine name to limit merge churn.

Agent compatibility decision: the privileged agent keeps its upstream identity for now (usque-agent binary, com.usque.agent launchd label, /Library/PrivilegedHelperTools/com.usque.agent install directory and control socket). Only the engine filename inside that directory changes to transque-engine. The maintenance helper recognizes a previous stock usque-engine solely to verify and roll back that install during replacement; candidate installs always write transque-engine, and the agent authorizes only the transque-engine path. Renaming the agent label/socket is a separate migration because it changes service identity and stock coexistence.
