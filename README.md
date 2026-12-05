<!-- header:start -->
<h1 align="center">GRAŃ</h1>

<p align="center">
  <a href="https://redzikowski.com/portfolio/gran-3d"><img src="docs/readme/icon.png" alt="GRAŃ" width="128" height="128"></a>
</p>

<p align="center">
  <strong>Trójwymiarowy atlas gór na komputer i telefon: rzeczywisty model terenu, znakowane szlaki z OpenStreetMap, trasy z wariantami, mapy offline i punkty z komentarzami turystów.</strong><br>
  <em>A 3D mountain atlas for computer and phone: a real terrain model, marked trails from OpenStreetMap, routes with alternatives, offline maps and points with hikers&#x27; comments.</em>
</p>

<p align="center">
  <a href="https://redzikowski.com/portfolio/gran-3d"><img alt="download" src="https://img.shields.io/github/v/release/BlackSingularities/gran-3d?label=download&color=fe7d37&filter=v*"></a>
  <a href="https://buycoffee.to/adamredzikowski"><img alt="support buycoffee.to" src="https://img.shields.io/badge/support-buycoffee.to-ff5f5f"></a>
  <a href="https://paypal.me/AdamRedzikowski"><img alt="support PayPal" src="https://img.shields.io/badge/support-PayPal-0070ba"></a>
  <img alt="Windows 10+" src="https://img.shields.io/badge/Windows-10%2B-0078D4">
  <img alt="Android 8+" src="https://img.shields.io/badge/Android-8%2B-34A853">
  <img alt="iPhone & iPad" src="https://img.shields.io/badge/iPhone%20%26%20iPad-iOS%2015%2B-555555">
</p>

<p align="center">
  <img src="docs/readme/screenshot-1.webp" alt="GRAŃ" width="860">
</p>
<!-- header:end -->

Natywny program dla Windows i Androida (Rust, wgpu, egui – ten sam kod na obu systemach): trójwymiarowy atlas gór łączący rzeczywisty model terenu z siecią znakowanych szlaków z OpenStreetMap, z narzędziami analitycznymi — wysokością względną, wyznaczaniem tras z wariantami, polem widoczności, linią wzroku, cieniami o dowolnej porze dnia i przelotem kamery nad trasą.

Jeden plik `Gran.exe`, bez przeglądarki, Node i lokalnego serwera. Dystrybucja przez [redzikowski.com](https://redzikowski.com/portfolio/gran-3d) (pliki z GitHub Releases tego repozytorium). Repozytorium nie zawiera danych gór: teren, zdjęcia, szlaki i punkty pobierane są w miarę oglądania mapy, a w menedżerze map (przycisk „Mapy” albo `D`) można zapisać obszary do pracy bez internetu.

## Instalacja

| platforma | plik | uwagi |
| --- | --- | --- |
| Windows 10/11 (64-bit) | `GRAN-Setup-<wersja>.exe` | instalator dla wszystkich użytkowników (`Program Files`, okno UAC, wybór folderu), skróty, deinstalacja z Panelu sterowania, aktualizacje z redzikowski.com |
| iOS i iPadOS 15+ | `GRAN-iOS-<wersja>.ipa` (osobne wydania `ios-v…`, niepodpisany – instalacja przez AltStore lub Sideloadly) | ten sam program co na Androida (Metal), mapy w pamięci urządzenia bez kopii iCloud, pliki przez aplikację Pliki, o nowej wersji program powiadamia i otwiera stronę pobierania |
| Android 8+ (ARM 64-bit, Vulkan lub OpenGL ES 3) | `GRAN-Android-<wersja>.apk` (osobne wydania `android-v…`, numeracja od 1.0.0) | ta sama funkcjonalność, układ na telefon (dolny pasek narzędzi, arkusz szczegółów), gesty, miejsce na dane w pamięci albo na karcie SD, aktualizacje z redzikowski.com (podpis zgodny z wersją 1.x) |

Instalacja na wersji 1.x (Electron) usuwa ją jej własnym deinstalatorem i zachowuje dane. Przy pierwszym uruchomieniu kreator pyta o **folder na dane map** (podfolder `GRAN-dane`), **maksymalny rozmiar** (1–500 GB) i obszary do pobrania na start. Kafle terenu wersji 1.x (także LiDAR) są importowane w tle.

## Funkcje

### Nowe w 4.0
- **Android** – pełna wersja programu z układem na telefon i gestami.
- **Mapy offline** – pobieranie zaznaczonego obszaru (teren, zdjęcia, szlaki, nazwy, drogi, lasy) w wybranej szczegółowości; pobrane obszary są chronione przed sprzątaniem, a tryb offline odcina sieć.
- **Punkty i komentarze** – punkty na mapie z komentarzami dla innych turystów, publikowane przez redzikowski.com po moderacji, z kolejką do wysłania bez internetu.

### Teren
- Teren kaflowy z poziomami szczegółów (drzewo czwórkowe Web Mercator, siatka 64×64 na kafel, fartuchy maskujące szczeliny, krzywizna Ziemi), dane wczytywane w wątkach wokół kamery, a do czasu wczytania – fragmenty kafli nadrzędnych.
- **Ortofotomapa** GUGiK (PL), ČÚZK (CZ), ZBGIS (SK), basemap.at (AT), swisstopo SWISSIMAGE (CH) i Provincia di Bolzano (Tyrol Południowy) do ~0,6 m na bliskich kaflach w stylu satelitarnym, a w obszarach „LiDAR i ortofoto” – **model LiDAR 3 m** (NMT GUGiK w PUWG-1992 przeliczany do Web Mercatora, DMR 5G ČÚZK).
- **Pokrycie terenu z OSM** (wody, lasy, kosodrzewina, piargi) wypiekane do masek sektorów i używane w cieniowaniu.
- Style: **teren** (piętra roślinności zależne od wysokości, nachylenia i ekspozycji, śnieg według daty, barwy jesieni), **satelita** (Sentinel-2 cloudless), **mapa**, **hipsometria**, **nachylenie jak na mapach lawinowych**, **ekspozycja**.
- **Słońce według daty i godziny** (NOAA, czas lokalny strefy oglądanego miejsca), **cienie rzucane przez rzeźbę** liczone w tle, perspektywa powietrzna i niebo z poświatą Słońca.
- Poziomice z automatycznym cięciem, siatka kilometrowa, przewyższenie ×1–3, MSAA i skalowanie rozdzielczości renderu.

### Trasy
- Graf szlaków z relacji `route=hiking|foot` OSM (kolory PTTK z `osmc:symbol`) w sektorach ~50×50 km łączonych bez szwów; wysokości z modelu terenu co ~10 m.
- **Warianty naraz**: najszybsza, najkrótsza (po powierzchni), najmniej podejść, najłatwiejsza (unika T4–T6) i objazdy metodą kar; zbieżne warianty łączone.
- Dowolna liczba punktów pośrednich, przeciąganie punktów, menu pod prawym przyciskiem.
- **Trasa przez teren**: A* po modelu (16 kierunków), funkcja Toblera, limit nachylenia.
- Metryki: dystans w rzucie i po powierzchni, linia prosta i krętość, podejścia/zejścia z histerezą, czas wg **reguły PTTK** lub **DIN 33466** z tempem i skalą SAC, **punkty GOT PTTK**, maks. nachylenie, ocena trudności.
- **Profil wysokości** barwiony nachyleniem, z pasem kolorów szlaków, mijanymi punktami, wariantami w tle i kursorem zsynchronizowanym z mapą.
- **Przelot kamery** nad trasą, eksport i import **GPX**, KML i GeoJSON (także przeciągnięciem pliku na okno), **kurs FIT na zegarek** (Garmin, Suunto, Wahoo, Coros) z planowanym czasem, otwieranie trasy w **Mapy.com**, **link `gran://`** z widokiem i punktami trasy (rejestrowany przez instalator, otwierany też z wyszukiwarki).

### Analizy
- **Soczewki** (`H` `W` `O`): ta sama wysokość (pas ± lub poziomica), wysokość względna, widoczność z miejsca pod kursorem; kliknięcie przypina, `Esc` odpina.
- **Pole widoczności** (32 km, krzywizna Ziemi i refrakcja, oko 1,7/10/30/100 m) z powierzchnią i listą widocznych szczytów.
- **Pomiar po terenie** i **linia wzroku** między dwoma punktami.
- **Panorama** z dowolnego miejsca z odległościami do szczytów.

- **Zamknięte szlaki** z OSM (także sezonowo) na mapie i jako ostrzeżenie przy trasie, **trasy narciarskie**, **dojazd do początku trasy** (najbliższe stacje, przystanki i parkingi, rozkład jazdy).

### Warunki
Prognoza pogody dla wysokości punktu i na trasie w porze przejścia, komunikaty lawinowe (Tatry: TOPR i SLP HZS, Europa: służby EAWS, USA: avalanche.org), czas lokalny strefy oglądanego miejsca, **komunikat turystyczny TPN** (zamknięte szlaki, zagrożenia), godziny otwarcia schronisk ze stanem „otwarte teraz”.

### Interfejs
**Paleta poleceń (`Ctrl+K`)** ze wszystkimi poleceniami, pełna obsługa klawiatury, **wysoki kontrast** (`Ctrl+H`) i **skala interfejsu** 75–200%.
Wyszukiwarka (`/`) szczytów, schronisk, przełęczy, szlaków (także po kolorze) i miejsc w Europie (Nominatim), panel informacji, karta „Mapa i światło”, presety jakości z licznikiem klatek, skróty klawiszowe (`?`), kompas, podziałka, odczyt kursora (współrzędne, wysokość, nachylenie, ekspozycja), zrzut ekranu (`S`).

## Dane na dysku

```text
<folder>\GRAN-dane\
  areas.json                    obszary zapisane do pracy bez internetu
  tiles\dem\z\bx_by.gpk         teren (u16 co 1/8 m + LZ4), paczki 16×16 kafli
  tiles\sat\z\bx_by.gpk         zdjęcia satelitarne (JPEG), paczki 16×16 kafli
  tiles\ortho\z\bx_by.gpk       ortofotomapa krajowa (JPEG 512 px)
  sectors\9_x_y.json.lz4        szlaki i punkty OSM sektora
  land\9_x_y.png                pokrycie terenu sektora (R woda, G las, B skały/zarośla)
```

Po przekroczeniu limitu najdawniej używane paczki są usuwane; zapisane obszary i model globalny (do z6) zostają. Ustawienia: `%APPDATA%\GRAN\gran.json` (i `datadir.txt` dla deinstalatora).

Źródła: teren **Terrarium** (AWS Open Data: SRTM, EU-DEM), LiDAR **NMT GUGiK** i **DMR 5G ČÚZK** (import z wersji 1.x), zdjęcia **Sentinel-2 cloudless 2020 © EOX** (CC BY-NC-SA 4.0), szlaki i punkty **© OpenStreetMap** (ODbL) przez Overpass API.

## Budowanie

```bash
cargo run              # tryb deweloperski
cargo test
cargo build --release  # target/release/Gran.exe
```

Instalator: `makensis /DVERSION=<wersja> build\gran.nsi` (NSIS 3). Wydanie: podbij `version` w `Cargo.toml`, dodaj `build/release-notes/<wersja>.md` i scal zmiany do `main` – workflow `.github/workflows/build.yml` uruchomi testy, zbuduje i podpisze program oraz instalator, utworzy tag `v<wersja>` i opublikuje wydanie z `latest.yml`. Podpis cyfrowy (sekrety): `WIN_CSC_LINK` (certyfikat .pfx w base64) i `WIN_CSC_KEY_PASSWORD`.

Zmienne do testów: `GRAN_WIZARD_PAGE=folder|limit|areas`, `GRAN_CAPTURE=plik.png` i `GRAN_CAPTURE_AFTER=sekundy`; `APPDATA` / `LOCALAPPDATA` w katalogu tymczasowym dają czyste ustawienia.

---

**Projekt i wykonanie: [redzikowski.com](https://redzikowski.com)**

<a href="https://buycoffee.to/adamredzikowski" target="_blank"><img src="https://buycoffee.to/static/img/share/share-button-dark--pl.png" style="width: 351px; height: 92px" width="351" height="92" alt="Postaw kawę dla adamredzikowski na buycoffee.to"></a>
<a href="https://paypal.me/AdamRedzikowski" target="_blank"><img src="https://img.shields.io/badge/PayPal-Wesprzyj%20przez%20PayPal-0070ba?style=for-the-badge&logo=paypal&logoColor=white" height="46" alt="Wesprzyj przez PayPal"></a>

## Plakaty

<!-- posters:start -->
<p align="center">
  <img src="docs/posters/windows.png" alt="GRAŃ – Windows" width="400">
  <img src="docs/posters/android.png" alt="GRAŃ – Android" width="400">
  <img src="docs/posters/ios.png" alt="GRAŃ – iPhone i iPad" width="400">
</p>

<p align="center"><a href="https://redzikowski.com/portfolio/gran-3d">redzikowski.com/portfolio/gran-3d</a></p>
<!-- posters:end -->
