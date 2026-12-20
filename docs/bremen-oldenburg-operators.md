# Bremen–Oldenburg: passenger operators

Research snapshot: 20 December 2026. Individual services and diversions can
change; the operator reported by the provider for a particular trip takes
precedence over any line-level generalization.

- **NordWestBahn** operates the Regio-S-Bahn Bremen/Niedersachsen, including
  RS3 and RS30, which connect Bremen and Oldenburg. Regio-S-Bahn is the
  network/service brand, not a separate operator. Source:
  [NordWestBahn network](https://www.nordwestbahn.de/de/regio-s-bahn/service/liniennetz).
- **DB Regio** operates RE1 in the Expresskreuz network; Bremen's regional
  rail report lists the Norddeich–Bremen service. Source:
  [Bremen rail report, 2025](https://bau.bremen.de/sixcms/media.php/13/Teil%20A_BdV%20SPNV%20im%20Land%20Bremen%202025_Endf.pdf).
- **DB Fernverkehr** operates IC services on the corridor, including IC56.
  Some trains may also be represented under a regional-service identity,
  so feed records cannot safely be counted as separate physical trains
  without further matching. Source:
  [DB IC56 service information](https://verkehrslage.bahnhof.de/de/detail/3bfd7f5f-9eae-42c4-a00e-d9fec8603037).

RE18 serves the Oldenburg–Wilhelmshaven corridor but should not be assumed
to pass the Beispielstandort observation point on the Oldenburg–Bremen line. The VBN
[corridor timetable](https://www.vbn.de/service/linienfahrplaene) lists
multiple services and operators; it does not establish that every service
crosses every observation point.

The UI prefers service marks for ICE, IC, and RS-prefixed Regio-S-Bahn lines;
otherwise it shows DB or NordWestBahn only when trip details explicitly
identify that operator. Unknown services/operators are not assigned a logo.

The source SVGs come from Wikimedia Commons:

- [Deutsche Bahn AG-Logo.svg](https://commons.wikimedia.org/wiki/File:Deutsche_Bahn_AG-Logo.svg)
- [NordWestBahn 2016 logo.svg](https://commons.wikimedia.org/wiki/File:NordWestBahn_2016_logo.svg)
- [IC-Logo.svg](https://commons.wikimedia.org/wiki/File:IC-Logo.svg)
- [ICE-Logo.svg](https://commons.wikimedia.org/wiki/File:ICE-Logo.svg)
- [Regio-S-Bahn Bremen logo](https://commons.wikimedia.org/wiki/File:Logo_Regio_S_Bahn_Bremen.svg)

The display renders these marks in monochrome. Their licences and trademark
caveats are recorded in `assets/LOGOS.md`; in particular the ICE logo is
licensed under CC BY-SA 3.0 Germany.
