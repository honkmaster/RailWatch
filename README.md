# Railwatch for Kindle

Railwatch is a native KUAL-launched Kindle dashboard that estimates when
passenger trains will pass a location you choose. It targets the Kindle
Paperwhite 2 (6th generation, firmware 5.12.2.2); an adapted build has also
been launched successfully on a Kindle 4 non-touch (firmware 4.1.4). It
uses FBInk to draw a grayscale dashboard and does not use the Kindle browser.

![Railwatch dashboard preview with synthetic train data](docs/preview.png)

Landscape layout:

![Landscape dashboard preview with synthetic train data](docs/landscape-preview.png)

Large-type portrait layout:

![Large dashboard preview with synthetic train data](docs/large-preview.png)

When two trains have the same displayed countdown, the shared view shows both:

![Shared next passages preview with synthetic train data](docs/shared-preview.png)

The previews use synthetic data and a public example location.

## Prerequisites and risks

- A Kindle with Wi-Fi. Railwatch targets the Kindle Paperwhite 2 (6th
  generation) with firmware 5.12.2.2. The adapted Kindle 4 non-touch build
  described below has also been launched successfully on firmware 4.1.4. Other
  models and firmware versions have not been tested; display layout, input and
  other device-specific behavior may need changes.
- A **jailbroken Kindle**, with KUAL installed and working. Jailbreaking and
  installing KUAL are separate from Railwatch and are not provided here. The
  method depends on the device and firmware; consult the
  [MobileRead Kindle Developer's Corner](https://www.mobileread.com/forums/forumdisplay.php?f=150)
  for current, device-specific guidance. Jailbreaking can damage the device or
  affect its warranty; back up your data and proceed at your own risk.
- FBInk installed at `/mnt/us/libkh/bin/fbink` on the Kindle. Railwatch does
  not install or bundle it. Confirm that path exists before launching.
- A computer with Rust (stable and rustup), `just`, and an ARM musl
  cross-compiler for building the Kindle executable. The deployment recipe
  below assumes macOS.

This is experimental software. Touch capture and background operation still
need further on-device verification; see the recovery notes below before
running it.

## Configuration

### Location and configuration file

Copy `config.example.json` to `config.local.json` and edit the copy for your
location. `config.local.json` is ignored by Git; keep backups of it separately
and check that private files are not tracked before publishing.

```json
{
  "version": 1,
  "name": "Bremen Hbf",
  "latitude": 53.0832,
  "longitude": 8.8131,
  "timezone": "Europe/Berlin",
  "label": "Beispielstandort",
  "contact_email": "",
  "automatic_refresh": false,
  "frontlight_off": false,
  "display_mode": "portrait",
  "track_direction": null
}
```

### Contact email

Set `contact_email` to your own contact email before running the app or a
probe. It is included in the HTTP User-Agent sent to Transitous so its
operators can contact the person responsible for the requests. Do not commit
your private configuration. Existing installations must add this field to
their Kindle configuration before upgrading.

### Display mode

Set `"display_mode"` to `"landscape"` for the six-row landscape layout,
`"portrait"` for the original layout, or `"large"` for a large-type
origin-to-destination portrait view that supports simultaneous trains. If omitted, it
defaults to portrait. The previous `"orientation"` setting remains supported;
use only one of the two settings. Edit `documents/railwatch.json` on
the Kindle (or edit `config.local.json` and explicitly run `just deploy-config`)
and restart Railwatch. Landscape rotates Railwatch's image, not the Kindle's
system display; turn the Kindle counterclockwise to view it. If the exit icon 
does not respond, use the physical power button or the KUAL stop action.

### Frontlight

To turn the Paperwhite 2 frontlight fully off while Railwatch runs, set
`"frontlight_off": true`. The app saves the current hardware brightness and
requests zero; its supervisor attempts to restore the saved value on exit.
This is opt-in and does not install a system patch. **Railwatch → Restore
frontlight** in KUAL stops the dashboard and retries restoration if necessary.
The recovery value is stored temporarily in `/tmp` and does not survive a
reboot. The Kindle's power service may override the request. Failures are
written to `railwatch.log`.

### Automatic refresh

`"automatic_refresh"` defaults to `false`. See
[Refresh and offline behavior](#refresh-and-offline-behavior) before enabling
automatic polling.

### Track direction

The route diagram normally places the train's origin on the left and its
destination on the right. To keep the physical sides consistent for trains in
both directions, set `track_direction` to the compass bearing **toward the
right-hand side** of the diagram. For example, `"track_direction": 90` points
right approximately east, placing Oldenburg to the left of Bremen on an
east–west section. Bearings are clockwise from north: north `0`, east `90`,
south `180`, west `270`. Use a value from `0` up to (but not including) `360`
that matches the local track near your location.

The app compares that bearing with the nearest segment of each train's route.
It reverses the labels and arrow for trains travelling the other way. The
labels are the train's actual origin and destination, not fixed station names.
This is an estimate based on route geometry, which may be inaccurate on curves,
junctions, or nearby tracks. Leave the field `null` or omit it to keep the
original behavior. If geometry is missing or nearly perpendicular to the
configured direction, the diagram falls back to origin-left; older cached
data has no direction until a fresh fetch succeeds.

## Install / launch

On macOS, install the Rust target with
`rustup target add armv7-unknown-linux-musleabihf --toolchain stable`. With
[just](https://just.systems/) and `arm-linux-musleabihf-gcc` available, run
`just deploy` while the Kindle is mounted. It builds and copies
the app and launcher, without changing the Kindle's existing configuration
or cache. Set `KINDLE_VOLUME`, `KINDLE_LINKER`, or `RUSTUP` if your paths
differ. `just --list` shows the other build, test, preview, and probe commands.
The deployment recipe expects `documents` and `extensions` directories on the
mounted Kindle. To install or replace your private location configuration
explicitly, run `just deploy-config`; this **overwrites**
`documents/railwatch.json` with `config.local.json`. Ordinary `just deploy`
does not overwrite it.

Alternatively, run `just kindle-build`, then manually copy the contents of
`kindle-extension/` and `target/armv7-unknown-linux-musleabihf/release/railwatch-kindle`
(renamed to `railwatch`) to `/extensions/Railwatch/` on the Kindle.
For either installation method, install your location config with
`just deploy-config` or manually copy it to `/documents/railwatch.json`.
Eject the Kindle cleanly, unplug it, open KUAL,
then select **Railwatch → Open train dashboard**.

### First-launch checklist

1. Check that KUAL, FBInk and Wi-Fi are working.
2. Verify your location and contact email in `documents/railwatch.json`.
3. Eject and disconnect the Kindle, then select **Railwatch → Open train
   dashboard** in KUAL.
4. Check the data timestamp and try the exit control.

### Experimental Kindle 4 non-touch

The Kindle 4 non-touch has a 600 × 800 display and no touchscreen or
frontlight. Build its soft-float executable with `just kindle4-build`, copy
`target/armv7-unknown-linux-musleabi/release/railwatch-kindle` as
`extensions/Railwatch/railwatch`, install the normal launcher scripts, and
create an empty `extensions/Railwatch/kindle4` file. This opts into scaling
the dashboard to fit the smaller screen; it does not change the Paperwhite
build. Install the Kindle-compatible FBInk separately at
`libkh/bin/fbink`, and set `frontlight_off` to `false` in its configuration.

The scaled dashboard and physical-button controls have been verified on a Kindle
4 non-touch running firmware 4.1.4. Background behavior still needs further
verification. The on-screen exit icon is not usable without touch. Keep the KUAL **Stop
dashboard** recovery action available; a restart may be needed if the device
interface cannot be reached.

The footer shows the battery percentage and, when detectable, whether external
power is connected. Readings update when the dashboard redraws; missing or
ambiguous power readings are left unknown.

## Exit and recovery

Tap the train icon in the top-right or briefly press the physical power button
to exit. Touchscreen support is experimental.
When a separate power-button input is detected, it captures touchscreen input
so taps do not operate the Kindle interface underneath. If the fallback cannot
be detected or input capture fails, touches may still reach that interface.
The launcher temporarily disables the screensaver, preserving its previous
setting, and restores it when the application exits. **Railwatch → Stop
dashboard** and **Railwatch → Restore sleep** are recovery actions in KUAL.
If the touchscreen mapping or power service doesn't work, consult
`extensions/Railwatch/railwatch.log`. A Kindle restart normally clears the
temporary screensaver setting; no persistent system setting is changed.

## Refresh and offline behavior

### Manual refresh (default)

The experimental framebuffer dashboard redraws at most every five minutes for
ten minutes, without making additional network requests. The data timestamp
indicates when the data was fetched; it is not the time the screen was last
redrawn. After ten minutes it displays a stale-data warning and stops
updating the dashboard, while keeping the screen awake until Railwatch is exited.
If the next manual refresh fails, the last successful snapshot for the same
coordinates is displayed as stale, without a countdown or position. The
snapshot is stored locally in `/extensions/Railwatch/cache.json`.
Start it again in KUAL to refresh. To stop
it early, return to KUAL and select **Railwatch → Stop dashboard**. The Kindle
home screen may redraw over it; this is not yet a full foreground application.

### Automatic refresh (optional)

Automatic polling is opt-in: after coordinating automated use with Transitous,
set `"automatic_refresh": true` in `documents/railwatch.json`. The map query
then runs every 1, 2, 5 or 15 minutes according to the time until the next
passage (5, 15, 60 or more minutes respectively). Trip details are cached in
memory for six hours. Errors trigger exponential backoff; Retry-After headers
are respected. No-known-train defaults to 15 minutes. The screen redraws
locally at most once per minute when a train is within 15 minutes, and
otherwise every five minutes; these redraws do not themselves make API calls.
If an empty response contradicts still-upcoming passages from the previous
snapshot, the app retains those data as unconfirmed and retries with backoff
(starting at about one minute). Once none of those passages remain visible,
an empty response is accepted as normal.
An expected passage remains visible for two minutes after its estimate,
labelled "Vorbeifahrt erwartet" with its estimated time, not as an observed passage. This experimental
background mode and touchscreen exit still need verification on the PW2; the
Kindle home screen can still redraw over this framebuffer-based dashboard.

In either mode, Railwatch requests a flashing full-screen refresh about once an
hour to reduce e-ink ghosting, even when showing stale or offline data. This
does not fetch new data. The flash and its effectiveness depend on the Kindle
and FBInk version and should be checked on the device.

## Data and limitations

### Passage estimates

The app requests data from Transitous when launched and estimates passage
times by interpolating along returned route geometry. Estimates are not GPS
positions and may be inaccurate. “Echtzeitprognose” means the estimate uses
real-time timetable updates; “Nach Fahrplan” means it uses scheduled times only.
Neither indicates a live train position. Routes up to 500 metres from the selected
coordinates are treated as candidates; nearby unrelated tracks can produce
false positives. Automatic polling is optional; the latest snapshot is cached
locally for offline recovery. The MVP does not snap coordinates to railway
infrastructure or support detailed trip pages. This is not a safety-critical
application.

### Trip details and codeshares

For the displayed trains, Railwatch also requests trip details to obtain
destinations: up to four trains in portrait or seven in landscape. Successful
details are cached in memory for six hours and reused during the same run;
the cache is cleared on restart. If details cannot be obtained, the dashboard
shows the next segment's stop as a `via` fallback.

For a possible IC 56 codeshare duplicate among those trains, Railwatch may also
request details for its matching partner outside that limit. It combines the
entries only when both operators, the IC and codeshare train numbers, the
direction and exact scheduled segment times agree and the match is unique.
The IC entry and its prediction are retained. Unconfirmed or ambiguous matches
remain separate; not all duplicate representations can be recognised.

### Delays and direction

When both real-time and scheduled segment times are usable, a positive delay is
estimated at the selected location by comparing the interpolated passing times.
Arrows in the upcoming list point toward the named destination; they do not
represent a compass direction.

### Service usage

Transitous is a volunteer-run service. Check its current API and usage policy
before repeated/permanent use. Requests identify the application, version, and
configured contact email in the User-Agent. The Kindle must have Wi-Fi access.

## Licences and attribution

- Transit data: [Transitous data sources](https://transitous.org/sources/).
- Map data: [© OpenStreetMap contributors (ODbL)](https://www.openstreetmap.org/copyright).

Railwatch's original source code and documentation are licensed under the
[MIT License](LICENSE).

Third-party assets are **not** covered by the MIT licence:

- The bundled Inter font is licensed under the SIL Open Font License; see
  [`assets/Inter-OFL.txt`](assets/Inter-OFL.txt).
- The provider and service logos (including their SVG sources and PNG
  derivatives) have separate copyright and trademark conditions; see
  [`assets/LOGOS.md`](assets/LOGOS.md). In particular, the ICE logo is licensed
  under CC BY-SA 3.0 Germany and has attribution and share-alike requirements.

The executable embeds these assets, so distributing it also requires complying
with their applicable terms. The MIT licence grants no rights to the logos'
trademarks.
