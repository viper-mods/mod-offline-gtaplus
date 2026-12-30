# Changelog

## v0.1.0-beta.1

- Initial beta release of **Offline GTA+ Entitlement** (`viper_offline_gtaplus.dll`).
- Drives GTA VI `1.0.2.1`'s native `rlScMembership::SetMembershipInfo` (`RVA 0x3DBB130`) under its recursive mutex (`RVA 0x98911E0`) so `GtaPlusProvider` -> `g_EntitlementMgr` unlocks `subscription` (`0x03DB484E`), UnlockMgr `0x01BAD7D5`, *"Collect your Venturas BLVD Elegy"* (`0x93812CA8`), and Caledonia Boulevard Garage.
- Added hook-tolerant 32-byte prologue verification (safe alongside LMB 0.9.1 / multi-mod setups).
- Added Mod Menu with persisted ON/OFF toggle, live entitlement diagnostics, manual re-apply, Caledonia Boulevard Garage warp, and `'90 Annis Elegy` spawn helper.
