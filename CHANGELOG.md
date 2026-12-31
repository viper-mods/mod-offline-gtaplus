# Changelog

## v0.1.0-beta.2

- Fixed false `prologue mismatch at CritSecLock (RVA 0x4B40)` when LMB 0.9.1 or third-party mods install an inline detour (`E9`, `FF 25`, `48 B8`, etc.) followed by `0xCC`/`0x90` alignment padding: extended `CritSecLock` verification to 48 bytes, added `0xCC`/`0x90` padding skipping across all common x64 detour encodings, and logged actual live bytes on any mismatch.
- Upgraded the Elegy spawn helper to discover `'90 Annis Elegy` (`0xD3A19CECE719C563`) vehicle presets directly from GTA VI `1.0.2.1`'s live `CVehiclePresetManager` (`RVA 0x0A922F18`), automatically rank the non-default high-mod Standout (**Venturas BLVD Elegy**) preset first, stream the model in one click via `g.sequence`, and apply it via `VEHICLE::_APPLY_VEHICLE_PRESET_BY_HASH` (`0x6641A3E95C5A9BCF`, applied on spawn and re-applied 400 ms later).
- Added an `Elegy Preset` menu row to inspect or cycle any discovered `'90 Annis Elegy` presets (plus `Stock`).

## v0.1.0-beta.1

- Initial beta release of **Offline GTA+ Entitlement** (`viper_offline_gtaplus.dll`).
- Drives GTA VI `1.0.2.1`'s native `rlScMembership::SetMembershipInfo` (`RVA 0x3DBB130`) under its recursive mutex (`RVA 0x98911E0`) so `GtaPlusProvider` -> `g_EntitlementMgr` unlocks `subscription` (`0x03DB484E`), UnlockMgr `0x01BAD7D5`, *"Collect your Venturas BLVD Elegy"* (`0x93812CA8`), and Caledonia Boulevard Garage.
- Added hook-tolerant 32-byte prologue verification (safe alongside LMB 0.9.1 / multi-mod setups).
- Added Mod Menu with persisted ON/OFF toggle, live entitlement diagnostics, manual re-apply, Caledonia Boulevard Garage warp, and `'90 Annis Elegy` spawn helper.
