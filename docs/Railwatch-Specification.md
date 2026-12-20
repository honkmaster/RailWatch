# Railwatch — requirements, research and implementation notes

**Status:** concept / technical feasibility established  
**Research snapshot:** 19 December 2026, approximately 22:41 CET  
**Scope:** private, non-commercial project; web application first. Hardware dashboard is optional.  
**Working title:** Railwatch (not a final product name).

## 1. Product vision

A personal railway radar for people who live near a railway line. Instead of finding a station or planning a journey, the user selects an arbitrary geographic location and sees which passenger trains are approaching or expected to pass the corresponding railway point, in either direction.

The primary question is: **What train is passing near me, or will pass here next, and when?**

This is analogous to a flight radar, but public German railway data usually describe journeys and predicted station events rather than continuously measured GPS positions. The system must clearly distinguish estimates from observations.

### 1.1 Functional requirements — MVP

- **R1 — Select location:** allow the user to click/tap anywhere on an interactive map, without entering station names or train numbers. Optionally offer browser geolocation after explicit permission.
- **R2 — Automatic snapping:** obtain actual railway infrastructure, find the nearest point on a railway polyline, and show both the selected location and snapped observation point, including their distance.
- **R3 — Confirmation:** highlight the candidate railway corridor and allow another track/corridor to be selected or the point moved. Parallel tracks on the same corridor should be detectable as one observation location; separate intersecting corridors must not be silently merged.
- **R4 — Persistence:** save one or more named observation locations locally; support editing, deletion, and JSON import/export. Default to the last selected point.
- **R5 — Discover journeys:** retrieve trains around the observation point and for a configurable look-ahead window (initially 120 minutes). Include trains that pass without stopping at nearby stations; use geometry, not merely a station's departures.
- **R6 — Match journeys:** determine whether each journey actually traverses the selected corridor and crosses the observation point; identify direction. Do not equate geographic proximity alone with a passage.
- **R7 — Estimate passage:** calculate the scheduled and, where possible, predicted time at the observation point using travel times and distance along the route.
- **R8 — Upcoming passages:** show a chronological list with countdown, local time, line/category, train number if provided, operator, destination/direction, delay and data quality.
- **R9 — Current traffic:** optionally display estimated train positions on the map, with train direction and a clear visual distinction between predicted and reported locations.
- **R10 — Refresh:** update predictions periodically while the page is active and update countdowns locally without new network queries. Display last successful refresh time and degraded/stale states.
- **R11 — Detail:** selecting a train opens its route, station times, next stops and available disruption/cancellation information.
- **R12 — Coverage:** support regional rail, S-Bahn, IC/EC/ICE when provided. Freight, empty stock and engineering trains are not guaranteed and should be explicitly described as uncovered.

### 1.2 Non-functional requirements

- Responsive browser UI for desktop and mobile, with an optional high-contrast large-display mode.
- Coordinate-driven and not hard-coded to Oldenburg. Oldenburg is the initial test region.
- No mandatory account, commercial service or paid API for the initial prototype.
- Avoid excessive calls to community infrastructure; cache, deduplicate concurrent requests, use provider-aware backoff and refresh only when useful.
- Preserve user privacy: store exact observation coordinates locally where possible, send only necessary geographic queries to external services, and avoid telemetry by default.
- Display attribution, source, update timestamp and confidence; never represent scheduled or interpolated locations as measured GPS.
- Gracefully handle incomplete responses, unavailable providers, stale feeds and offline mode.
- Keep provider-specific DTOs separate from normalized domain models and UI.
- Not a safety-critical railway monitoring, crossing-warning or operational dispatch system.

### 1.3 Deferred features

Multiple source fusion, native SwiftUI client, web push, widgets, historical prediction calibration, community reporting of unknown trains, standalone E-Ink device, self-hosted MOTIS, nationwide raw-feed ingestion. None is required for the initial version.

## 2. Research: what actually worked in Oldenburg

The following values come from real HTTP requests and parsing on 19 December 2026, not simulated data. These are one-time snapshots, not a long-term reliability or accuracy study. No train passage was independently observed in the field.

| Source | Test result | Returned data |
|---|---|---|
| Transitous MOTIS v6 map/trips | HTTP 200 | Time-window and area-based trip segments, route polylines, timetable and real-time predictions |
| Transitous MOTIS v6 trip | HTTP 200 | Full RS 3 journey, intermediate stops, predicted times, operator, geometry |
| GTFS.de nationwide real-time | HTTP 200 | Protobuf; 29,371 TripUpdates, 340 ServiceAlerts, 0 VehiclePositions |
| GTFS.de regional static with shapes | HTTP 200 | 121,828,288-byte ZIP |
| GTFS.de long-distance static with shapes | HTTP 200 | 111,903,296-byte ZIP |
| VBN/Connect real-time JSON | HTTP 200 | 3,087 TripUpdates, no VehiclePositions, about 4.86 MB |
| Transitous older v1 geocode and map/initial test URLs | HTTP 404 | Do not assume old API paths still work |

### 2.1 Transitous area query

Test window: 19 December 2026, 22:40–20 December 00:00 CET, corresponding to 21:40–23:00 UTC. Geographic query bounds cover the Oldenburg region. Zoom 12.

- 2,582 segment records across all transport modes (2,562 bus, 4 coach, 8 suburban, 8 regional rail).
- 16 railway segments across 9 distinct trip IDs.
- 12 of 16 railway segments had `realTime: true` (75% for this sample).
- All 16 railway segments had a polyline.
- RE 1 (DB Regio), RE 18 and RS 3 (NordWestBahn) appeared. RS 30 and IC/ICE did not appear in this particular late-evening area response; this does not establish missing coverage.

Selected response records, converted from UTC to CET:

| Train | Segment | Predicted departure–arrival | Scheduled arrival | Real-time flag |
|---|---|---|---|---|
| RE 18 (27755) | Oldenburg Hbf → Rastede | 22:30–22:46 | 22:46 | true |
| RS 3 | Bad Zwischenahn → Wechloy | 22:45–22:53 | 22:53 | true |
| RS 3 | Wechloy → Oldenburg Hbf | 22:53–22:57 | 22:57 | true |
| RS 3 | Oldenburg Hbf → Wechloy | 22:58–23:01 | 23:01 | true |
| RS 3 | Oldenburg Hbf → Wüsting | 23:05–23:10 | 23:10 | true |
| RE 1 (22940) | Rastede → Oldenburg Hbf | 23:11–23:20 | 23:21 | true |
| RE 18 (75337) | Sandkrug → Oldenburg Hbf | 23:23–23:33 | 23:29 | true |
| RE 1 (22939) | Oldenburg Hbf → Rastede | 23:36–23:46 | 23:46 | false |

The RE 18 (27755) segment overlapped the query window even though its departure preceded the start. In another record, RE 1 (4434), the predicted departure from Hude and arrival in Oldenburg were both 23:25, despite a nonzero route distance. This demonstrates that real-time data must be validated and cannot be blindly interpolated.

Full RS 3 trip query returned Bad Zwischenahn → Wechloy → Oldenburg → Wüsting → Hude → Bookholzberg → Schierbrok → Hoykenkamp → Delmenhorst → Heidkrug → Bremen Neustadt → Bremen Hbf, with operator NordWestBahn and timestamp reasons including PREDICTED and PROPAGATED.

### 2.2 GTFS.de coverage comparison

The static regional and long-distance datasets were downloaded and read. Active Saturday services were selected using calendar.txt and calendar_dates.txt and joined to real-time TripUpdates using trip IDs. The table counts distinct static trips that have a stop at Oldenburg Hbf or Oldenburg-Wechloy. The third column counts trips from that whole service day with an ID present in the single live snapshot (not a percentage of all trips genuinely receiving live data throughout the day).

| Line | Active static trips on 19 Dec | Matched to snapshot, whole day | Static arrivals 22:40–24:00 | Matched in that window |
|---|---:|---:|---:|---:|
| RE 1 | 38 | 8 | 4 | 1 |
| RE 18 | 37 | 5 | 1 | 1 |
| RS 3 | 41 | 10 | 3 | 3 |
| RS 30 | 30 | 2 | 0 | 0 |
| IC56 (regional codesharing) | 13 | 0 | 0 | 0 |
| IC 56 (long-distance dataset) | 4 | 0 | 0 | 0 |

Five of eight regional trips with scheduled arrival in the late-evening window matched the snapshot. Codesharing and multiple datasets may describe the same physical train; do not sum these rows into a unique-train count without deduplication. No inference about full-day live coverage should be made from one snapshot.

The national GTFS-RT feed timestamp was 22:40:46 CET. It contained 29,371 TripUpdates, representing 29,290 distinct trip IDs in the parsed snapshot, and 340 alerts. No VehiclePositions were present. The VBN feed timestamp was 22:40:47 CET and all 3,087 entities contained TripUpdates.

### 2.3 Proof of concept: passage at arbitrary coordinate

An illustrative railway observation point was selected from an actual decoded Transitous polyline on the Oldenburg–Rastede line: latitude 53.17983, longitude 8.20116. This is a test point, not the user's location.

The decoded segment length was approximately 12.20 km; the point is approximately 4.89 km along the segment from Oldenburg Hbf (7.31 km from Rastede in the reverse direction).

| Train | Direction | Computed passage (CET, 19 Dec) | Quality |
|---|---|---|---|
| RE 18 (27755) | Rastede | 22:36:25 | Real-time-based estimate, already past at retrieval |
| RE 1 (22940) | Oldenburg | 23:16:24 | Real-time-based estimate |
| RE 1 (22939) | Rastede | 23:40:00 | Schedule-based estimate |

These calculations demonstrate feasibility of locating journeys at arbitrary rail points and estimating passages. They do not prove prediction accuracy or actual physical passage. The production UI should generally show rounded minutes, rather than misleading second-level precision.

## 3. API guide and provider strategy

### 3.1 Transitous — recommended primary prototype provider

Transitous provides a hosted MOTIS 2 service with JSON and no API key. It is the simplest starting point because route geometry and time estimates are already combined.

- Base URL: https://api.transitous.org
- API policy and official documentation links: https://transitous.org/api/
- Source attribution: https://transitous.org/sources/
- Map endpoint schema: https://skmtc.dev/motis-project/apis/motis-api/docs/api/v6/map/trips/get
- Trip endpoint schema: https://skmtc.dev/motis-project/apis/motis-api/docs/api/v6/trip/get
- MOTIS project: https://github.com/motis-project/motis

Reproduce the historical test (replace time bounds with current UTC timestamps for live results; historical availability is not guaranteed):

```bash
curl -G 'https://api.transitous.org/api/v6/map/trips' \
  -H 'User-Agent: Railwatch/0.1 (contact: YOUR_EMAIL_OR_PROJECT_URL)' \
  --data-urlencode 'min=53.10,8.35' \
  --data-urlencode 'max=53.20,8.12' \
  --data-urlencode 'zoom=12' \
  --data-urlencode 'startTime=2026-12-19T21:40:00Z' \
  --data-urlencode 'endTime=2026-12-19T23:00:00Z' \
  --data-urlencode 'precision=5'
```

Important: the tested API convention uses min = lower-right and max = upper-left coordinate pairs in latitude,longitude order. Do not assume GeoJSON ordering or generic min/max longitude semantics. Encoded Google polylines default to the documented precision 5 for this zoom; explicitly specify precision and decode consistently. Filter modes locally to RAIL, HIGHSPEED_RAIL, LONG_DISTANCE, NIGHT_RAIL, REGIONAL_FAST_RAIL, REGIONAL_RAIL, SUBURBAN (review the current enum). Avoid assuming every segment returned is a train or crosses the whole bounding box.

Relevant segment payload fields:
- trips[]: tripId, displayName (select all represented trip identities, not only the first)
- mode, routeColor
- from/to: name, stopId, lat, lon, tz
- departure, arrival, scheduledDeparture, scheduledArrival
- realTime
- polyline

Do not rely on the returned distance field as the length of the local segment; the sample contained values comparable to the full journey. Compute local length from the decoded geometry.

Detail endpoint example (historical trip ID):

```bash
curl -G 'https://api.transitous.org/api/v6/trip' \
  -H 'User-Agent: Railwatch/0.1 (contact: YOUR_EMAIL_OR_PROJECT_URL)' \
  --data-urlencode 'tripId=20261219_23:45_de-DELFI_3522548590'
```

Detail response contains legs, agencyName, routeShortName, tripShortName, headsign, source, realTime, cancelled, intermediateStops, legGeometry and other metadata. Arrival/departure timestamp reasons can help distinguish predicted vs propagated estimates. Fetch details only on demand or when necessary to resolve a match.

**Usage constraint:** the public service is volunteer-run and intended for open-source, non-commercial, light-resource applications. Light prototype testing is allowed before code publication; private non-commercial use does not automatically exempt a permanent deployment from open-source and resource-use requirements. Include application name, version and contact in User-Agent (or applicable browser Referer), attribute data sources and coordinate permanent automated/high-frequency usage with Transitous. The policy's 720 calls/day example specifically names expensive routing endpoints, not a blanket map endpoint quota. Do not infer permission for unlimited polling. If this is incompatible with a private closed-code or continuous deployment, use raw feeds or a self-hosted MOTIS instance instead, subject to original data licences. Verify current API schema and policy before implementation.

### 3.2 GTFS.de — independent schedule and real-time provider

- Documentation: https://www.gtfs.de/de/feeds/ and https://gtfs.de/de/realtime/
- Regional rail with geometry: https://download.gtfs.de/germany/rv_free/latest-shapes.zip
- Long-distance with geometry: https://download.gtfs.de/germany/fv_free/latest-shapes.zip
- Real-time Protobuf: https://realtime.gtfs.de/realtime-free.pb
- GTFS specifications: https://gtfs.org/documentation/overview/
- GTFS-RT schema: https://gtfs.org/documentation/realtime/reference/

The static archives include agency.txt, stops.txt, routes.txt, trips.txt, stop_times.txt, calendar.txt, calendar_dates.txt and shapes.txt. Relevant joins: trip_id, route_id, service_id, shape_id, stop_id. `shape_dist_traveled` was present in the downloaded shape and stop-time tables. Import active service days, including date exceptions; preserve GTFS times exceeding 24:00:00 and distinguish service date from civil date. Follow agency timezone and DST.

The national real-time feed is advertised as updating every 10 seconds, with TripUpdates and ServiceAlerts. Join using the correct static feed version and trip descriptor, including start_date/start_time when needed. Interpret canceled/deleted/skipped/added trips and stop updates according to the spec. Missing updates do not imply punctuality. Do not mistake stop-event delay for a vehicle's measured location.

A full national-feed request was ~6.6 MB at the test. At one fetch every 10 seconds, the uncompressed transfer would be approximately 2.4 GB/hour. Do not download this continuously in each browser or on an old hardware device. If needed, use one importer/cache, filter spatially and return compact normalized results. Static archives can be refreshed daily, preferably during a background import, with atomic version changes and retention of compatible IDs.

Licence: national real-time feed is published under CC BY-SA 4.0; static feeds are advertised under Creative Commons terms, with attributions included in downloads. Preserve and check exact current licence and attribution metadata before redistributing data.

### 3.3 VBN / Connect — optional local augmentation

- Documentation: https://www.vbn.de/service/entwicklerinfos/open-data-und-open-service/
- JSON: https://gtfsr.vbn.de/gtfsr_connect.json
- Protobuf: https://gtfsr.vbn.de/gtfsr_connect.bin
- Matching static data: https://connect-fahrplanauskunft.de/datenbereitstellung/

Public raw real-time endpoints were accessible without authentication. Updated every 60 seconds per VBN. JSON uses standard lowerCamelCase in the actual response; feed timestamps are strings in the observed JSON. VBN also offers individual routing services with a free API key on request, which is not required for this use case.

Use the matching Connect static dataset; do not join VBN trip IDs directly against GTFS.de or Transitous IDs. A dedicated regional feed may help fill or diagnose discrepancies, but it does not supply raw vehicle positions in the tested format.

### 3.4 Other candidates, not live-tested

- Official DB Timetables API: https://developers.deutschebahn.com/db-api-marketplace/ — station-level plan and real-time changes; account/API credentials and current terms required. Oldenburg Hbf EVA 8000291. Useful for supplementary checking, insufficient alone for arbitrary passage detection.
- RIS::Journeys: https://developers.deutschebahn.com/db-api-marketplace/apis/product/ris-journeys-netz — detailed journey events. Access conditions and coverage need individual verification.
- geOps: https://geops.com/ — commercial mobility/position services, not the initial free/private choice.
- Legacy transport.rest/db-rest radar endpoints are not a dependable basis after DB HAFAS changes. Reverify any replacement before adopting.

### 3.5 Source fusion (later)

Don't call all three feeds for every screen refresh. GTFS.de aggregates VBN and other data, and Transitous uses DELFI and related upstream data. Multiple sources can carry identical or derived observations. The same source reported twice is not independent confirmation.

Normalize operator, public line/train number, service date, endpoints, ordered stops, direction and planned time. Retain all provider-specific identifiers and provenance. Match exact IDs within a compatible namespace, then use a conservative composite match based on train number or line/operator, service date, adjacent stops and scheduled departure tolerance. Never merge merely because two trains are near each other. Keep ambiguous candidates separate. Prefer fresh, explicit predictions for the relevant event over older/propagated ones, retain conflicts for diagnostics, and avoid overwriting known cancellation with a stale timetable. Handle codeshares and multiple segments of the same physical service.

## 4. Geospatial configuration and matching

Use OpenStreetMap railway infrastructure rather than the presence of current train journeys to discover the nearest railway. This works even at night when no trains run.

- Map UI: Leaflet or MapLibre GL JS; choose tiles with suitable terms, cache appropriately and attribute OpenStreetMap contributors.
- Infrastructure: Overpass API, initially small-radius query only on location selection. Documentation: https://wiki.openstreetmap.org/wiki/Overpass_API
- OpenRailwayMap is an optional additional visual layer: https://www.openrailwaymap.org/
- Turf.js or equivalent handles browser geometry: https://turfjs.org/; a metric local projection or PostGIS geometry/geography is also viable.

Example Overpass QL (test coordinate, query design not live-tested in the original research):

```overpass
[out:json][timeout:20];
way["railway"="rail"](around:1500,53.17983,8.20116);
out geom;
```

Submit via an appropriate Overpass endpoint with URL-encoded `data`, use timeout/backoff, and avoid per-refresh calls. Filter abandoned/disused/construction features and service tracks such as sidings, spurs and yards from the default mainline candidates, but make user correction available. Expand the search radius if no candidate is found. Never select an unrelated distant track silently.

### 4.1 Snapping

1. Convert coordinates to a local metric frame or use geodesic functions.
2. Compute the nearest point on every consecutive line segment (not only the closest mapped node).
3. Rank candidates by perpendicular distance; use infrastructure attributes and topological continuity for candidate corridor choice.
4. Display the snapped point, distance, candidate corridor and alternative candidates. Require confirmation where the result is ambiguous.
5. Persist a versioned configuration with original point, snapped point, selected OSM way IDs, local geometry, orientation, relevant parallel segments, source and timestamp. A configurable tolerance is a starting heuristic, not a guarantee of matching.
6. Store the observation point permanently; do not re-snap it every refresh.

### 4.2 Train geometry matching

Retrieve a padded area surrounding the observation corridor and include a look-back window for in-flight trains. A bounding box is only a discovery filter. Decode each segment polyline; filter relevant rail modes, and spatially match the segment against the stored corridor.

For a valid passage, require the train route to traverse a short neighborhood around the observation point, with compatible track alignment and direction. An isolated intersection, nearby parallel but unrelated route, long straight-line fallback, or a train ending short of the point must not generate a false passage. A gate perpendicular to the local track tangent plus surrounding overlap/heading checks is a useful implementation strategy. Handle multiple crossings in loops, trips that reverse direction, exact segment boundaries, adjoining duplicate records, station dwell and nearby switches.

Use a geometry tolerance (initial experiment: 20–50 m, adjustable/validated per corridor) and preserve uncertainty when the data cannot resolve the track. For two tracks belonging to one corridor, detect each matching train once. Do not claim exact track number from estimated geometry.

## 5. Prediction engine

For an ordered segment A→B with decoded route points, compute cumulative geodesic or projected lengths. Let L be total segment length and d be the distance along the segment from A to the projected observation point.

```text
fraction = d / L
scheduledPassage = scheduledDepartureA
                  + fraction * (scheduledArrivalB - scheduledDepartureA)
predictedPassage = predictedDepartureA
                  + fraction * (predictedArrivalB - predictedDepartureA)
```

Use departure from the upstream stop and arrival at the downstream stop, not the upstream arrival or downstream departure; exclude dwell from travelling time. For partial real-time data, propagate a known offset only when the model explicitly permits it and label the result as estimated. If the point lies in a stopping area, treat arrival/dwell/departure as a range rather than assuming transit speed.

Reject invalid coordinates, empty geometries, degenerate lengths, impossible time order, zero travel time for nonzero distance, implausible derived speeds and missing event times. Revert to a valid schedule estimate if available, otherwise suppress the passage. Do not present a stale estimate as new ground truth.

For estimated current position t, use fraction clamp((t-departure)/(arrival-departure),0,1), then interpolate along cumulative polyline distances, not latitude/longitude start-to-end straight lines. Distinguish dwell, pre-departure and post-arrival. Advance countdowns from a stable clock, without fetching on every UI tick.

### 5.1 Data quality states

| Quality | Meaning |
|---|---|
| Measured position | Fresh actual vehicle coordinate; none was available from tested public feeds |
| Real-time estimate | Interpolated from fresh explicit or propagated station predictions |
| Scheduled estimate | Interpolated from scheduled times only |
| Stale | Last known value is retained with visible age |
| Unknown/canceled | Insufficient or invalid data, or trip canceled |

Show prediction quality per passage rather than declaring the entire application live. Start with minute-level estimates and collect field observations to derive empirical error bands. No guaranteed accuracy target has yet been established. Later refinements could use station-specific travel profiles, observed train speeds and calibrated uncertainty; avoid pretending acceleration data are available.

## 6. Web-first implementation architecture

Initial stack recommendation (a proposal, not a fixed requirement):

- TypeScript + Vite + React, or a lightweight equivalent.
- Leaflet + a suitable OSM tile provider, Turf.js for snapping, projection, bearing and line-distance operations.
- Provider adapters and UI-independent prediction module.
- LocalStorage or IndexedDB for settings and small caches.
- Optional lightweight local Node/TypeScript or Rust/Axum service only if needed for browser CORS, custom headers, source caching or future raw GTFS ingestion. Hosting is not required for the first local development version.
- Vitest or equivalent for deterministic geospatial/time tests; Playwright for browser flows.

A pure browser prototype is possible only if live upstream CORS and attribution/header requirements permit it; not verified by the earlier CLI requests. Test this first. Browser JS cannot set a custom User-Agent reliably. If necessary and permitted, use a small same-origin proxy with identifying headers, rate limiting, caching and no open-proxy endpoint. Do not scrape or circumvent upstream restrictions.

```text
Web UI / map / upcoming passages
               |
       Application service
               |
   Observation point + prediction engine
              / \
     Geo matching  TrainDataProvider interface
         |                  |
     OSM/Overpass       Transitous adapter
                      [optional GTFS/VBN adapters]
```

Suggested repository layout:

```text
src/
  domain/             # Provider-neutral models
  geometry/           # Snapping and linear referencing
  predictions/        # Passage and position estimation
  providers/
    transitous/
    gtfs/             # Later
    vbn/              # Later
    overpass/
  application/        # Query, caching and refresh orchestration
  ui/                 # Map, setup, passages, details, settings
  persistence/        # Local settings and export/import
tests/
  fixtures/           # Small anonymized/synthetic response samples
  unit/
  integration/
  e2e/
```

Minimal normalized model (illustrative TypeScript):

```typescript
type Coordinate = { lat: number; lon: number };
type Quality = 'measured' | 'realtimeEstimate' |
  'scheduledEstimate' | 'stale' | 'unknown' | 'cancelled';

type ObservationPoint = {
  id: string;
  name: string;
  selectedLocation: Coordinate;
  snappedLocation: Coordinate;
  corridor: Coordinate[][]; // parallel rail geometries
  osmWayIds: string[];
  trackToleranceMeters: number;
  timeZone: string;
};

type TrainSegment = {
  provider: string;
  tripId: string;
  serviceDate?: string;
  line?: string;
  trainNumber?: string;
  operator?: string;
  headsign?: string;
  mode: string;
  from: { id: string; name: string; location: Coordinate };
  to: { id: string; name: string; location: Coordinate };
  scheduledDeparture: string;
  scheduledArrival: string;
  predictedDeparture?: string;
  predictedArrival?: string;
  geometry: Coordinate[];
  quality: Quality;
  fetchedAt: string;
  sourceTimestamp?: string;
};

type Passage = {
  tripKey: string;
  observationId: string;
  scheduledAt?: string;
  predictedAt?: string;
  direction: string;
  quality: Quality;
  source: string;
  fetchedAt: string;
};

interface TrainDataProvider {
  segments(region: BoundingBox, window: TimeWindow,
           signal?: AbortSignal): Promise<TrainSegment[]>;
  trip?(id: string, signal?: AbortSignal): Promise<unknown>;
}
```

Define BoundingBox and TimeWindow explicitly; use ISO-8601 UTC for instant interchange, timezone-aware local display and careful conversion of GTFS service dates. Do not leak provider-specific bounding-box coordinate ordering into the domain.

### 6.1 UI structure

- Setup: full map with click/tap marker, snapped point, highlighted candidate corridor and distance, confirm button.
- Dashboard: prominent next passage countdown; chronological upcoming list with direction, estimated time, delay, quality and train number; small map with estimated positions and observation point.
- Train detail: full journey stop sequence, relevant segment, schedule vs prediction, operator and disruption state.
- Settings: saved positions, time window, corridor/tolerance correction, export/import, attribution, data freshness.
- Optional display-only view: large typography and high contrast, no controls except settings access.

### 6.2 Refresh and network behavior

Start conservatively with manually triggered refresh and agreed low-frequency foreground updates. Proposed prototype defaults: local countdown every second, only periodic network refresh (e.g. 2–5 min while the tab is active, subject to provider approval), no automatic background polling when hidden. Deduplicate identical queries; cache route geometry longer than predictions. On retryable errors use exponential backoff and jitter; respect Retry-After. Provide stale timestamps and never assume a failed response means no trains. A permanent wall dashboard may need a different data source/hosting agreement. Optimize after measuring response size and freshness; a short spatial window can still return many non-rail segments.

## 7. Milestones and acceptance criteria

1. **API spike:** reproduce map and trip requests, normalize real-time fields, verify browser CORS or implement authorized proxy. Save small test fixtures, document terms and errors.
2. **Point setup:** map selection, railway discovery, snapping, corridor confirmation and saved JSON config. Test curved geometry, parallel rail, crossings, and no rail nearby.
3. **Passage MVP:** fetch relevant journeys, filter rail, match the corridor, calculate both time variants, deduplicate and show upcoming list. Reproduce the historical Oldenburg–Rastede example from a fixture within rounding tolerance.
4. **Map and details:** show smooth local estimated positions, distinct quality labels, train detail and robust stale/error/empty states.
5. **Field validation:** record observed passages near a safe public location or from home; compare predicted vs actual, median absolute error, 90th-percentile error, detection rate, false positives and coverage by line/quality. Do not conflate heard but unidentified trains with validated matches.
6. **Optional data fusion:** add GTFS.de/VBN only if measured coverage/freshness issues justify complexity; implement source matching, conflict logging and fallback.
7. **Optional deployments:** responsive PWA, native app, or Kindle dashboard.

MVP acceptance: user can select any supported rail-adjacent location, confirm a valid corridor, see estimated upcoming passenger trains in both directions without naming a station, differentiate schedule and real-time estimates, change location and reload without losing configuration, and recover clearly from a failed provider. No untested source should be marked as providing measured train GPS.

## 8. Optional subsection: Kindle / E-Ink deployment

This is explicitly not an MVP dependency. The confirmed hardware is Kindle Paperwhite **7th generation (Paperwhite 3/PW3, 2015)**, not the first-generation Paperwhite. Screen resolution 1072 × 1448, 300 ppi, 16 grayscale levels, ARM Linux.

Existing model-specific project: https://github.com/pusi77/kindle-dash-pw3 (tested on PW3 with firmware 5.11.1.1). Handles scheduled wake-up, Wi-Fi, PNG display and suspend-to-RAM. It can fetch an image or invoke a custom script; it does not itself implement train predictions.

Possible variants:
- Browser-first companion: web app or small LAN service renders monochrome PNG and Kindle only downloads and displays it.
- Autonomous Kindle: portable Rust ARM binary or Python application fetches compact data, reads exported observation config and renders PNG locally; FBInk/eips for drawing. Verify ABI, TLS certificates, package availability, power management and actual memory requirements on hardware.

Do not put the entire national GTFS feed on the Kindle or expect it to render continuous animation. Prefer a simple next-train list, a schematic corridor, minute-level countdown and visible last update. Use adaptive display refresh and occasional full refresh to limit ghosting; network polling must independently comply with source policy.

Configuration remains outside the Kindle: export versioned JSON from the web app, transfer via USB or authorized local network. The exact firmware version is unknown; inspect it before choosing the jailbreak. Back up files, avoid unplanned firmware updates/resets, check current compatibility at https://kindlemodding.org/jailbreaking/. Jailbreaking and firmware changes carry data-loss and device risk. This work has not been started or tested.

## 9. Open decisions and limitations

- Project name, UI framework and deployment target are provisional. Web-based app is the only selected initial target.
- Exact user observation location is not specified; the research used a public illustrative railway coordinate in Oldenburg.
- Public Transitous policy for a permanent private installation and practical CORS/refresh constraints must be resolved. One-time testing does not guarantee ongoing availability.
- Overpass rail snapping is a proposed approach, not yet validated in a live end-to-end configuration workflow.
- Raw VBN static data were not downloaded/joined; the VBN snapshot was inspected independently.
- All API coverage measurements are dated snapshots. No long-term prediction validation, measured GPS feed, freight train coverage or hardware deployment has been demonstrated.
- Decide whether a second data provider is needed only after testing the web MVP.

**Recommended next action:** build the web-based map selection and Transitous-backed passage proof of concept, validate against real observations, then decide whether to add data sources or additional display hardware.
