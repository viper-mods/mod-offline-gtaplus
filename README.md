# Offline GTA+ Entitlement (`viper_offline_gtaplus`)

Activates GTA+ membership state through GTA VI `1.0.2.1`'s own native `rlScMembership::SetMembershipInfo` event pipeline (zero code patches) so GTA+ subscribers playing on offline PC runtimes (**VODKA**, **Darner**, **LARP**, **VIctory**) can unlock **"Collect your Venturas BLVD Elegy"** after Chapter 3's **Car Service** mission along with the **Caledonia Boulevard Garage** and weapon locker.

## Why this is needed

In GTA VI `1.0.2.1`, `CEntitlementManager`'s XStore provider only checks `specialedition` (Ultimate Edition) and `vicecitypack` (Vice City Pack) — that is why runtime `LARP_OWNED` flags unlock those packs but cannot unlock GTA+. GTA+ (`0x24FBBFB7`) is evaluated by `GtaPlusProvider` against Rockstar Social Club's `rlScMembership` table, which stays uninitialized offline. Calling `rlScMembership::SetMembershipInfo` under its recursive mutex drives the game's full native entitlement cascade cleanly without patching code.

## Features

- **Default ON & automatic save-load sync** (persisted via `mods/viper-offline-gtaplus/store.txt`): automatically re-broadcasts `SetMembershipInfo` until `Ent(sub)=MOUNTED(5)`, `Unlock(01BAD7D5)=YES`, and `Bit18=1` are all active after save load.
- **Note on Chapter 3 unlock timing**: The `'55 Vapid Stanier` (Vice City Pack) unlocks at the start of Chapter 3, whereas **"Collect your Venturas BLVD Elegy"** & the **Caledonia Boulevard Garage** unlock after completing Brian's **Meet the Heders** and Raul's **Car Service** mission. You can still spawn the exact Venturas BLVD Elegy (`0xCBDEC502`) at any time from the Mod Menu.
- **Zero code patches & runtime-aware prologue verification** (accepts VODKA/LARP `gs:[0x58]` -> `CALL rel32 + NOP` TLS rewrites as well as `E9` / `FF 25` / `48 B8` / `49 BB` inline detours + `0xCC`/`0x90` padding on `sysCritSec::Lock`).
- **Standardized Mod Menu** (auto-assigned a free `F5`–`F12` key in VIper's **Key Bindings** tab):
  - `GTA+ Offline Entitlement` ON/OFF toggle
  - Live status & entitlement diagnostics (`HasMem`, `Ent(sub)`, `Unlock(01BAD7D5)`, `SubSt`, `Bit18`)
  - `Re-Apply Entitlement Now`
  - `Warp to Caledonia Blvd Garage` (`-670.7, 1385.5, 3.7`, Crosstown)
  - `Spawn Venturas BLVD Elegy` (async full-ECS vehicle request + native `VEHICLE::_APPLY_VEHICLE_PRESET_BY_HASH` with pinned Venturas BLVD preset `0xCBDEC502`, no cheats stat)
  - `Elegy Preset` selector (cycles `Venturas BLVD (0xCBDEC502)` and all other discovered `'90 Annis Elegy` presets + stock)

## Build

```sh
cargo test --target aarch64-apple-darwin
cargo build --release --target x86_64-pc-windows-msvc
python3 ../../scripts/pe-check.py --strict target/x86_64-pc-windows-msvc/release/viper_offline_gtaplus.dll
```
