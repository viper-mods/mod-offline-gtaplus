# Offline GTA+ Entitlement (`viper_offline_gtaplus`)

Activates GTA+ membership state through GTA VI `1.0.2.1`'s own native `rlScMembership::SetMembershipInfo` event pipeline (zero code patches) so GTA+ subscribers playing on offline PC runtimes (**VODKA**, **Darner**, **LARP**, **VIctory**) can unlock **"Collect your Venturas BLVD Elegy"** after Chapter 3's **Car Service** mission along with the **Caledonia Boulevard Garage** and weapon locker.

## Why this is needed

In GTA VI `1.0.2.1`, `CEntitlementManager`'s XStore provider only checks `specialedition` (Ultimate Edition) and `vicecitypack` (Vice City Pack) — that is why runtime `LARP_OWNED` flags unlock those packs but cannot unlock GTA+. GTA+ (`0x24FBBFB7`) is evaluated by `GtaPlusProvider` against Rockstar Social Club's `rlScMembership` table, which stays uninitialized offline. Calling `rlScMembership::SetMembershipInfo` under its recursive mutex drives the game's full native entitlement cascade cleanly without patching code.

## Features

- **Default ON** when installed (persisted via `mods/viper-offline-gtaplus/store.txt`).
- **Zero code patches & hook-tolerant prologue verification** (accepts `E9` / `FF 25` detours on shared routines like `sysCritSec::Lock`).
- **Standardized Mod Menu** (auto-assigned a free `F5`–`F12` key in VIper's **Key Bindings** tab):
  - `GTA+ Offline Entitlement` ON/OFF toggle
  - Live status & entitlement diagnostics (`HasMem`, `Ent(sub)`, `Unlock(01BAD7D5)`, `SubSt`, `Bit18`)
  - `Re-Apply Entitlement Now`
  - `Warp to Caledonia Blvd Garage` (`-670.7, 1385.5, 3.7`, Crosstown)
  - `Spawn '90 Annis Elegy` (clean vehicle request, no cheats stat)

## Build

```sh
cargo test --target aarch64-apple-darwin
cargo build --release --target x86_64-pc-windows-msvc
python3 ../../scripts/pe-check.py --strict target/x86_64-pc-windows-msvc/release/viper_offline_gtaplus.dll
```
