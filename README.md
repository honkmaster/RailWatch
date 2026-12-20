# Railwatch for Kindle Paperwhite 2

Native KUAL-launched dashboard for the Kindle Paperwhite 2 (6th generation,
firmware 5.12.2.2). It uses the FBInk binary already present in `libkh/bin` to
draw a grayscale image dashboard in Inter. It does not use the Kindle browser.
Inter is distributed under the SIL Open Font License; see
`assets/Inter-OFL.txt`.

## Coordinates

Edit `config.example.json` and save it on the Kindle as
`documents/railwatch.json`. The coordinate in the example is the supplied
test location; replace it with your own latitude and longitude if needed.

```json
{
  "version": 1,
  "name": "Zuhause",
  "latitude": 53.0832,
  "longitude": 8.8131,
  "timezone": "Europe/Berlin",
  "label": "Beispielstandort"
}
```

## Install / launch

Copy the contents of `kindle-extension/` and the compiled `railwatch` binary
to `/extensions/Railwatch/` on the Kindle. Copy your location config to
`/documents/railwatch.json`. Eject the Kindle cleanly, unplug it, open KUAL,
then select **Railwatch → Open train dashboard**.
The experimental framebuffer dashboard redraws its countdown every minute for
up to ten minutes, without making additional network requests. Its data
timestamp remains the original fetch time. Start it again to refresh. To stop
it early, return to KUAL and select **Railwatch → Stop dashboard**. The Kindle
home screen may redraw over it; this is not yet a full foreground application.

## Data and limitations

The app makes one request to Transitous when launched and estimates passage
times by interpolating along returned route geometry. Estimates are not GPS
positions and may be inaccurate. Routes up to 500 metres from the selected
coordinates are treated as candidates; nearby unrelated tracks can produce
false positives. Current MVP does not poll automatically,
save train results offline, snap coordinates to railway infrastructure, or
support detailed trip pages. This is not a safety-critical application.

Transitous is a volunteer-run service. Check its current API and usage policy
before repeated/permanent use. The Kindle must have Wi-Fi access.
