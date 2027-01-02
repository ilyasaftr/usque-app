package net.klawu.transque

/** Keeps tile presentation separate from full diagnostics and contains recovery-read failures. */
internal object TileControlPolicy {
    fun recoveryPresentation(hasRecoveryProfile: () -> Boolean): QuickSettingsTileState.Presentation =
        try {
            if (hasRecoveryProfile()) QuickSettingsTileState.active() else QuickSettingsTileState.inactive()
        } catch (_: Exception) {
            // A failed read is unknown; it must not crash the colocated VPN process.
            QuickSettingsTileState.pending("checking")
        }

    inline fun <T> snapshotFor(
        what: Int,
        tileSnapshot: () -> T,
        fullSnapshot: () -> T,
    ): T =
        when (what) {
            TransqueVpnService.MSG_TILE_SNAPSHOT, TransqueVpnService.MSG_TILE_TOGGLE -> tileSnapshot()
            else -> fullSnapshot()
        }
}
