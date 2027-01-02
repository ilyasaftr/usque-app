use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let proto_root = manifest.join("../../proto");
    let control = proto_root.join("transque/v1/control.proto");
    let agent = proto_root.join("transque/agent/v1/agent.proto");
    let protoc = protoc_bin_vendored::protoc_bin_path().expect("vendored protoc");

    // SAFETY: Cargo executes each build script in its own process. This changes
    // only the child environment used immediately by prost-build.
    unsafe {
        std::env::set_var("PROTOC", protoc);
    }

    let mut config = prost_build::Config::new();
    config.type_attribute(".", "#[derive(serde::Serialize, serde::Deserialize)]");
    config.type_attribute(".transque.agent.v1.RegionHelperPolicy", "#[derive(Eq)]");
    // Clipboard credentials travel only in the authenticated protobuf reply.
    // Logging/diagnostic JSON and Debug must never expose their bytes.
    config.field_attribute(".transque.v1.SensitiveClipboardValue.utf8", "#[serde(skip)]");
    for field in [
        ".transque.v1.TunnelHostRequest.command_json",
        ".transque.v1.TunnelHostRequest.tunnel_token",
        ".transque.v1.TunnelHostRequest.api_token",
        ".transque.v1.TunnelHostResponse.metadata_json",
        ".transque.v1.ProtonVpnRequest.sensitive_input",
        ".transque.v1.MozillaHelperGrant.pass",
        ".transque.v1.MozillaHelperGrant.host",
        ".transque.v1.ConnectRequest.mozilla_helper_grant",
        ".transque.v1.RetryRequest.mozilla_helper_grant",
        ".transque.v1.ProtonVpnResponse.sensitive_handoff",
        // Application identities and receipts belong only on the local wire.
        ".transque.v1.PerAppProxySettings.included_apps",
        ".transque.v1.PerAppProxySettings.excluded_apps",
        ".transque.v1.InstalledAppEntry.id",
        ".transque.v1.InstalledAppEntry.label",
        ".transque.v1.InstalledAppsResponse.apps",
        ".transque.v1.SavePerAppDraftRequest.expected_revision",
        ".transque.v1.SavePerAppDraftRequest.operation_id",
        ".transque.v1.PerAppDraft.revision",
        ".transque.v1.PerAppDraft.operation_id",
        ".transque.v1.SetPerAppRuntimeRequest.expected_token",
        ".transque.v1.SetPerAppRuntimeRequest.expected_revision",
        ".transque.v1.SetPerAppRuntimeRequest.operation_id",
        ".transque.v1.SetPerAppRuntimeRequest.reviewed_apps",
        ".transque.v1.PerAppRuntimeStatus.token",
        ".transque.v1.PerAppRuntimeStatus.applied_revision",
        ".transque.v1.PerAppRuntimeStatus.operation_id",
        ".transque.agent.v1.PrepareApplicationIngressRequest.operation_id",
        ".transque.agent.v1.PrepareApplicationIngressRequest.device_lease_id",
        ".transque.agent.v1.PrepareApplicationIngressRequest.image_paths",
        ".transque.agent.v1.PrepareApplicationIngressRequest.protected_image_paths",
        ".transque.agent.v1.ApplicationIngressRequest.action",
        ".transque.agent.v1.ApplicationIngress.ingress_id",
        ".transque.agent.v1.ApplicationIngress.operation_id",
        ".transque.agent.v1.ApplicationIngress.session_id",
        ".transque.agent.v1.ApplicationIngress.packet_session",
        ".transque.agent.v1.ApplicationEgressRequest.ingress_id",
        ".transque.agent.v1.ApplicationEgressRequest.target",
        ".transque.agent.v1.AcquireDirectEgressRequest.tunnel_local_endpoint",
        ".transque.agent.v1.DirectEgressLease.tunnel_local_endpoint",
    ] {
        config.field_attribute(field, "#[serde(skip)]");
    }
    config.skip_debug([
        ".transque.v1.TunnelHostRequest",
        ".transque.v1.TunnelHostResponse",
        ".transque.v1.SensitiveClipboardValue",
        ".transque.v1.ProtonVpnRequest",
        ".transque.v1.ProtonVpnResponse",
        ".transque.v1.MozillaHelperGrant",
        ".transque.v1.ConnectRequest",
        ".transque.v1.RetryRequest",
        ".transque.v1.PerAppProxySettings",
        ".transque.v1.InstalledAppEntry",
        ".transque.v1.InstalledAppsResponse",
        ".transque.v1.SavePerAppDraftRequest",
        ".transque.v1.PerAppDraft",
        ".transque.v1.SetPerAppRuntimeRequest",
        ".transque.v1.PerAppRuntimeStatus",
        ".transque.agent.v1.PrepareApplicationIngressRequest",
        ".transque.agent.v1.ApplicationIngressRequest",
        ".transque.agent.v1.ApplicationIngress",
        ".transque.agent.v1.ApplicationEgressRequest",
        ".transque.agent.v1.AcquireDirectEgressRequest",
        ".transque.agent.v1.DirectEgressLease",
    ]);
    for message in ["RecoveryObservation", "RecoveryResourceObservation"] {
        config.type_attribute(format!(".transque.agent.v1.{message}"), "#[serde(default)]");
    }
    // Keep control envelopes small enough to pass cheaply across async queues.
    config.boxed(".transque.v1.ProfileList.shared_network_profile");
    config.boxed(".transque.v1.ControlRequest.payload.upsert_profile");
    config.boxed(".transque.v1.ControlRequest.payload.create_profile_with_identity");
    config.boxed(".transque.v1.ControlRequest.payload.reconfigure_active_profile");
    config.boxed(".transque.v1.ControlRequest.payload.save_network_settings");
    config.boxed(".transque.v1.ControlResponse.payload.network_settings");
    config.boxed(".transque.v1.EventEnvelope.payload.network_settings_changed");
    config.boxed(".transque.v1.ControlResponse.payload.status");
    config.boxed(".transque.v1.ControlResponse.payload.profile");
    config.boxed(".transque.v1.ControlResponse.payload.reconfigure");
    config.boxed(".transque.v1.ControlResponse.payload.connection_timeline");
    config.boxed(".transque.v1.ControlResponse.payload.network_quality");
    config.boxed(".transque.v1.ControlResponse.payload.vpn_gate_directory");
    config.boxed(".transque.v1.ControlRequest.payload.chain_profile");
    config.boxed(".transque.v1.EventEnvelope.payload.state_changed");
    config.boxed(".transque.v1.EventEnvelope.payload.exit_info_updated");
    config.boxed(".transque.v1.EventEnvelope.payload.network_quality_updated");
    config.boxed(".transque.v1.ConnectionSnapshot.network_quality");
    config.boxed(".transque.v1.NetworkQualityUpdated.snapshot");
    config.boxed(".transque.agent.v1.AgentState.plan");
    config.boxed(".transque.agent.v1.AgentState.replacement");
    config.boxed(".transque.agent.v1.TunnelReplacementStatus.target_plan");
    // The optional diagnostic extension must not inflate every Agent envelope.
    config.boxed(".transque.agent.v1.PlatformState.recovery_diagnostics");
    config.boxed(".transque.agent.v1.AgentError.linux_detail");
    config
        .compile_protos(&[control, agent], &[proto_root])
        .expect("compile protobuf contracts");
    println!("cargo:rerun-if-changed=../../proto/transque/v1/control.proto");
    println!("cargo:rerun-if-changed=../../proto/transque/agent/v1/agent.proto");
}
