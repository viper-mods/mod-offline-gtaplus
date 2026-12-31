# Changelog

## v0.1.0-beta.4

- **Fixed early-boot `Unlock(01BAD7D5)=NO` / `Bit18=0` race**: Previously, calling `SetMembershipInfo` at `t=0.1s` (before `g_UnlockMgr` finished loading/syncing the save) mounted `Ent(sub)=MOUNTED(5)` while leaving `Unlock(01BAD7D5)=NO` and `Bit18=0`, and the 1 Hz watcher stopped retrying because `Mem=1` was already set. The watcher now verifies full downstream propagation (`Mem=1 && Valid=1 && St=2 && Unlock(01BAD7D5)=YES && Bit18=1`) and automatically re-broadcasts `SetMembershipInfo` every 2 seconds until `g_UnlockMgr` and `Bit18` both flip active (no manual Re-Apply needed!).
- **Expanded Live Status diagnostics**: Now reports `FULL ACTIVE` vs `SYNCING`, plus `Bit15..18` (`SpecEd/VCPack/PreOrd/GTA+`) and `Unlock(4746FC61)` alongside `Unlock(01BAD7D5)` so GTA+ readiness can be compared directly against Vice City Pack (`'55 Vapid`) and Special Edition. Clarified Chapter 3 unlock order (`'55 Vapid` unlocks at start of Ch.3; Caledonia Blvd Garage + *"Collect your Venturas BLVD Elegy"* unlock after *"Meet the Heders"* + Raul's *"Car Service"*).

## v0.1.0-beta.3

- **Fixed `CritSecLock (RVA 0x4B40)` mismatch on VODKA / LARP**: VODKA/LARP's TLS rewriter replaces the 9-byte Xbox `mov rax, gs:[0x58]` (`65 48 8B 04 25 58 00 00 00`) at bytes `18..27` in-place with `call rel32; nop dword ptr [rax]` (`E8 ?? ?? ?? ?? 0F 1F 40 00`). Prologue verification now recognizes this in-place TLS rewrite while still verifying all 39 surrounding opcode bytes and tolerating leading inline detours + `0xCC`/`0x90` padding.
- **Fixed crash at `RVA 0x3815DCB` (`read 0x2e4`, `rax=0`) when spawning the Venturas BLVD Elegy**: `Game::spawn_vehicle` builds a bare `CVehicle` without ECS customization component `0x1E`, causing `CVehiclePresetManager::ApplyPreset` to dereference NULL. Spawning now uses RAGE9's official async `VehicleCreate_AsyncRequest` (`RVA 0x007920B0`), which attaches full ECS components/parts/lights, plus a strict pre-flight `ECS component 0x1E` check (`RVA 0x04E68150`) before every `VEHICLE::_APPLY_VEHICLE_PRESET_BY_HASH` call.
- **Pinned exact Venturas BLVD Elegy preset hash (`0xCBDEC502`)** as default index `0` (verified from Caledonia Boulevard Garage script data at `(-673.17, 1382.73, 2.37)` and live `CVehiclePresetManager` discovery), while keeping all other discovered `'90 Annis Elegy` presets cyclable in the menu.

## v0.1.0-beta.2

- Fixed false `prologue mismatch at CritSecLock (RVA 0x4B40)` when LMB 0.9.1 or third-party mods install an inline detour (`E9`, `FF 25`, `48 B8`, etc.) followed by `0xCC`/`0x90` alignment padding: extended `CritSecLock` verification to 48 bytes, added `0xCC`/`0x90` padding skipping across all common x64 detour encodings, and logged actual live bytes on any mismatch.
- Upgraded the Elegy spawn helper to discover `'90 Annis Elegy` (`0xD3A19CECE719C563`) vehicle presets directly from GTA VI `1.0.2.1`'s live `CVehiclePresetManager` (`RVA 0x0A922F18`), automatically rank the non-default high-mod Standout (**Venturas BLVD Elegy**) preset first, stream the model in one click via `g.sequence`, and apply it via `VEHICLE::_APPLY_VEHICLE_PRESET_BY_HASH` (`0x6641A3E95C5A9BCF`, applied on spawn and re-applied 400 ms later).
- Added an `Elegy Preset` menu row to inspect or cycle any discovered `'90 Annis Elegy` presets (plus `Stock`).

## v0.1.0-beta.1

- Initial beta release of **Offline GTA+ Entitlement** (`viper_offline_gtaplus.dll`).
- Drives GTA VI `1.0.2.1`'s native `rlScMembership::SetMembershipInfo` (`RVA 0x3DBB130`) under its recursive mutex (`RVA 0x98911E0`) so `GtaPlusProvider` -> `g_EntitlementMgr` unlocks `subscription` (`0x03DB484E`), UnlockMgr `0x01BAD7D5`, *"Collect your Venturas BLVD Elegy"* (`0x93812CA8`), and Caledonia Boulevard Garage.
- Added hook-tolerant 32-byte prologue verification (safe alongside LMB 0.9.1 / multi-mod setups).
- Added Mod Menu with persisted ON/OFF toggle, live entitlement diagnostics, manual re-apply, Caledonia Boulevard Garage warp, and `'90 Annis Elegy` spawn helper.
