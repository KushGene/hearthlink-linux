# Changelog

## 1.6.2 (2027-01-02)

- **WowUtils (Bridge 1.3.0):** updated character uploads to schema v2 (`game`, region validation, client-side roster filtering, unambiguous `rulesetId` for WoW Forever, and `itemCache2` → `items` `worn`/`bags`/`bank` + `itemsUpdated`); `wowutils_data.toc` now copies `## Interface:` from the sibling `wowutils.toc` (fallback `120007`).
- **TradeSkillMaster:** removed the `TradeSkillMaster_AppHelper` addon requirement, warning, and CurseForge link (no longer needed by the latest TSM release).
- **Dismissible partial addon notices:** the "missing in some WoW versions" callout in WowUtils and Wowhead can now be permanently dismissed (clearing the `Health::Attention` status as well) when you intentionally only use an addon in selected WoW versions.
- **CurseForge app deep links:** CurseForge addon links across WowUtils, TradeSkillMaster, and wowaudit now detect an installed CurseForge desktop app (ignoring third-party handlers like Prism Launcher) and open `curseforge://install?addonId=<ID>` directly, falling back to the browser when not installed.

## 1.6.1 (2026-12-29)

### Missing addons & status clarity

- Added a unified callout banner (`ui::callout`) for missing addons, missing WoW folders, errors (with a **Retry** button), and pending in-game reloads (with **Got it**).
- Missing addons and missing WoW folders now propagate to `Health::Attention` in Overview, sidebar, and tray across Wowhead, WowUtils, wowaudit, ForeverDB, ForeverWowCraft, and TradeSkillMaster.
- Added per-flavor addon status chips so multi-version setups clearly show which WoW folder is missing an addon.
- Wowhead: fixed the Looter column so it distinguishes **Not installed**, **No data yet**, **Up to date**, and pending files instead of showing `sent` when missing.
- Wowhead: fixed Retail `DBCache.bin` hotfix re-upload loop when duplicate entries share the same highest `push_id` (keep only the latest record per `(file_id, entry_id)` and log manifest save failures).
- wowaudit: also warns when loot history addons (RCLootCouncil_wowaudit or Gargul) are missing; TradeSkillMaster now checks for `TradeSkillMaster` and `TradeSkillMaster_AppHelper`.
- ForeverDB & ForeverWowCraft: added direct **Install addon** actions, cached addon checks in the background worker, and filtered CLI `"Ctrl+C to stop"` lines out of the Activity log.

### Usability & settings

- Added a native **Browse…** folder picker (XDG Desktop Portal with `zenity`/`kdialog` fallback) in Settings, without extra dependencies.
- Folder path errors now show below the field instead of overwriting the text input; **Use this folder** is primary only when changed; detected active installs show an **Active** badge.
- Added **Enter** submission for the WoW folder field and wowaudit Team API key.
- Moved the first-run welcome banner and **Done, go to the overview** action to the top of Settings.
- Added **Sync all** on Overview, separated active and turned-off services, made full cards clickable, and switched enabled cards in `Attention`/`Error` state to contextual setup actions.
- Added two-step inline confirmation buttons for destructive actions (`Log out`, `Unlink`, team `Remove`, TSM `Remove the app`).
- Added an **Issues** filter (warnings & errors) to the Activity log, **Settings…** to the tray menu, clickable `~/`-shortened paths, and unified **Log in / Log out** terminology.
- Added English and German UI localization (`System`, `English`, `Deutsch`) across the app, tray menu, notifications, and services.
- Added an in-app **What's new** view with an unread badge for curated, user-friendly release highlights.
- GitHub releases now extract the matching section from `CHANGELOG.md` with a compare diff link, and publish the same notes in `hearthlink-update.json`.
- Performance: read only the PE `.rsrc` section for WoW executable versions (serialized across startup threads), switched Wowhead `DBCache.bin`/`WDB` scanning to zero-copy with `(mtime, size)` caching, shared a 4-second `/proc` cache, throttled busy spinners (~12.5 FPS), paused idle repaints while hidden/minimized, backed off `wowhead::sync_loop` when WoW is not running, sent tray DBus updates only on state changes, and staggered initial background checks.

### Visual refinements

- Redesigned Settings → Services rows to two-line left-aligned layout with hairline dividers and right-aligned toggles.
- Converted Wowhead and WowUtils tables to full-width zebra-striped rows with right-aligned monospace numbers (and hid headers when empty).
- Decoupled toggle switch color (amber accent) from status green, capped content width to 920 px on wide monitors, and increased spacing above action buttons.

## 1.6.0 (2026-12-28)

- Removed the Goblinwise service (the Goblinwise server is no longer operated).
- Wowhead: updated to follow Wowhead Client 2.0.9852.9516 (upload branch tag for WoW Forever PTR/Beta changed from `CLASSICPLUS` to `CLASSICPLUSPTR`).
- wowaudit: updated to follow desktop client 1.0.15 (added `softReserveInfo` to wishlist exports, Gargul wishlist writing into `Gargul_wowaudit/Data/db.lua`, and Gargul loot history uploads).
- WowUtils: updated to follow WowUtils Bridge 1.2.0 (added `X-WowUtils-Bridge-Games` header and `runningGames` heartbeat field, per-game `data.lua` routing, exclusion of WoW Forever groups from RCLootCouncil loot history, and WoW Forever loot window, award, and presence sync).

## 1.5.0 (2026-11-11)

### Goblinwise (new)

- Installs and updates the Goblinwise Ledger addon in WoW Forever (zip from goblinwise.eu,
  checked against the SHA-256 the site lists).
- Lets goblinwise.eu/ledger read the addon's SavedVariables from `http://127.0.0.1:47291` while
  Hearthlink runs. Only the Goblinwise site may read it (CORS allow-list, Host check against DNS
  rebinding); nothing is sent anywhere. Off until you turn the service on.
- goblinwise.eu stays allowed while the website setting points at a local test server, so a
  leftover development setting no longer hides Hearthlink from the site.

## 1.4.1 (2026-11-09)

### Updater

- DEB/RPM updates failed with "Failed to obtain authentication": `pkcon --noninteractive` told
  polkit not to show a password dialog. Hearthlink now installs the package through PackageKit's
  D-Bus API and lets polkit ask for authorization.
- Installs from DEB/RPM on 1.4.0 or older still have the old updater: install this release once
  manually (e.g. `sudo dnf install ./Hearthlink.x86_64.rpm` or `sudo apt install ./Hearthlink.amd64.deb`).

## 1.4.0 (2026-11-09)

### Tray

- Each service has its own submenu (status, its action, "Show in Hearthlink") with a status dot
  on its icon, instead of two lines per service in the main menu.
- New: **Upload everything now**, **Notifications** (Off / Important only / All) and
  **Start with my desktop** right in the tray menu.
- The tray icon gets an amber or red dot when a service needs attention or has an error, and
  shows when a Hearthlink update is available.
- Without a tray host, closing the window minimizes it instead of hiding it for good.

### Notifications

- Three levels instead of on/off. *Important only* (default) leaves out finished uploads and
  syncs and new versions of the Windows apps. Turned-off notifications stay off.

### Look and texts

- ForeverWowCraft: the routes show one realm per line and can be read in full.
- `hearthlink --page <service|overview|settings>` opens that page, also in a running Hearthlink.
- "1 day ago" instead of "1 days ago".
- New README with current screenshots.

- Calmer pages: shorter texts on every service page; versions, paths, logs and links moved
  into a closed **Details** card; long explanations are tooltips now.
- ForeverDB: the status says "Last upload 4 minutes ago" without the long list of counts
  (hover the row on its page for the full line). The ForeverDB_Helper row only shows while
  that old addon is still installed.
- Overview: compact service cards with status dot, a summary line ("5 of 6 services on · all
  good"), a **Turn on** button on turned-off services, and the update card only when an update
  is there.
- Settings: sections *Tray and startup*, *Notifications*, *Hearthlink updates* and *About*.
  "Start hidden in the tray" is gone: Hearthlink starts hidden from the autostart entry and
  shows its window when you open it yourself.
- No more "newer Windows app" notices for ForeverDB, ForeverWowCraft and TradeSkillMaster,
  which run the official apps and keep them current.

## 1.3.1 (2026-11-08)

### Hearthlink updates

- Add **Check for updates**, **Install update** and a restart action to Overview and Settings.
  Background checks notify only; installation always requires a click.
- Select the matching x86_64 AppImage, tar.gz, DEB, RPM or Flatpak automatically. Verify size
  and SHA-256 before installation. Local executables and AppImages are replaced atomically
  with a backup; packages use the system installer and Flatpak retains its installation scope.
- Release CI publishes an HTTPS checksum catalog alongside all five packages, allowing
  update checks without the GitHub API. The catalog is not independently signed.

### Fixes

- Enable the native clipboard backend and text selection in the Activity log.
- ForeverWowCraft: retry transient GitHub failures and fall back to the official release
  list when the latest-release endpoint times out. Downloads still require a matching SHA-256.
- "Install or update the addon" now checks for a newer helper first and also works before
  the helper is installed. Report installation failures instead of treating them as success.

## 1.3.0 (2026-11-07)

### New: TradeSkillMaster

- Hearthlink installs, updates and starts the official TradeSkillMaster app for Linux: it
  downloads the AppImage from TSM's update server (checked against the SHA-512 listed there),
  or takes a matching one from Downloads / `~/Applications`, and unpacks it, so it runs
  without FUSE/libfuse2 and from the Flatpak.
- Adds TradeSkillMaster with its icons to the app menu (`TradeSkillMaster.desktop`, the app's
  own desktop name, so its window gets the icon too). A TSM menu entry from another install is
  left alone.
- The app is tied to Hearthlink: it starts with Hearthlink and closes with it (also when
  Hearthlink is killed), and closes when the service is turned off. The app's own "Run at
  startup" entry is removed; the menu entry runs `hearthlink --open-tsm`, which opens it
  through the running Hearthlink (or starts Hearthlink).
- New versions are checked every 6 hours; the app is restarted to put one in place.
- "Open the app" on the overview and in the tray.
- Apps Hearthlink starts get the session's `WAYLAND_DISPLAY` back (Hearthlink drops it for
  itself to run through XWayland); without it Electron gave up on Wayland sessions.
- Off until turned on (the app is about 150 MB).

## 1.2.0 (2026-11-05)

### Wowhead: follows Wowhead Client 2.0.9801.37696

- In-game sync for WoW Forever: the Looter's new Sync button sends your profile and
  character data to Wowhead while you play, without closing the game. Hearthlink sees the
  saved request and sends what it asks for to wowhead.com, like the Windows client. It only
  runs while that game runs (Hearthlink now tells which WoW is running, so a running retail
  client doesn't count), needs you to be logged in, and is on by default (Options:
  "In-game sync for WoW Forever").
- With character data off (or for an excluded account), uploads now also leave out
  `wlProfileData` and `wlCharacterData` (the Looter's new Character Export part), not only
  `wlExportData`. Before, these two were sent anyway.

## 1.1.0 (2026-11-03)

### New: ForeverWowCraft (WoW Forever)

- Hearthlink installs, updates and runs the official
  [ForeverWowCraft Helper](https://github.com/ForeverWowCraft/ForeverWowCraft-Helper): it sends
  the auction prices the ForeverWowCraft Scanner addon saves, writes your professions' routes
  (`/fwc`) and the scan lists into the game, and keeps the Scanner and Plans addons installed.
- The helper is open source Python (MIT) and runs as it is: Hearthlink downloads the official
  release from GitHub, checks it against the SHA-256 GitHub lists, updates it when a new
  version is out (checked every 6 hours) and runs it with the system's Python 3.10 or newer.
  Hearthlink only does its Windows parts: tray icon, autostart and choosing the game folder.
- A Windows helper in a Wine/Proton prefix is taken over: its sender name, what it sent and
  its routes, so it carries on under the same name. The service is on by default only then.
- Its page shows the helper and addon versions, the sender name, the last prices sent and
  the routes, with "Send prices now", "Fetch routes now" and "Install or update the addon".

### Other changes

- The rpm and deb packages depend on `python3` (3.10 or newer). The Flatpak brings Python
  along.
- ForeverDB and ForeverWowCraft share how Hearthlink recognises WoW Forever game folders.

## 1.0.0 (2026-10-27)

First release: Wowhead, WowUtils (with heartbeat and RCLootCouncil loot history), wowaudit
and ForeverDB.
