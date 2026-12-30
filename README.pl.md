<div align="center">

<a href="assets/icon/sondalink-512.png"><img src="assets/icon/sondalink-512.png" alt="Logo SondaLink" width="128"></a>

# SondaLink

**Lekki, szybki klient SSH, SFTP i FTP w jednym oknie.**

[English](README.md) | Polski

[![CI](https://github.com/Pascold/SondaLink/actions/workflows/ci.yml/badge.svg)](https://github.com/Pascold/SondaLink/actions/workflows/ci.yml)
[![Najnowsze wydanie](https://img.shields.io/github/v/release/Pascold/SondaLink?sort=semver)](https://github.com/Pascold/SondaLink/releases/latest)
[![Pobrania](https://img.shields.io/github/downloads/Pascold/SondaLink/total)](https://github.com/Pascold/SondaLink/releases)
[![Licencja: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](#licencja)
[![Rust 1.95+](https://img.shields.io/badge/rust-1.95%2B-orange?logo=rust)](https://www.rust-lang.org)
[![Platformy](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey)](#instalacja)
[![PR mile widziane](https://img.shields.io/badge/PRs-welcome-brightgreen)](CONTRIBUTING.md)

<a href="docs/screenshot.png"><img src="docs/screenshot.png" alt="SondaLink z plikami serwera obok jego terminala" width="820"></a>

</div>

SondaLink to mała, jednoplikowa aplikacja desktopowa do pracy na zdalnych
maszynach: terminal i pliki serwera obok siebie oraz kolejka przesyłania,
która działa dalej, gdy pracujesz. Nie potrzebuje instalatora: jej okno
korzysta z web view, który system już ma.

## Funkcje

- **Sesje** w folderach, z wyszukiwaniem. Hasła trafiają do systemowego
  magazynu haseł (Menedżer poświadczeń Windows, pęk kluczy macOS, Secret
  Service na Linuksie), nigdy do pliku.
- **Terminal SSH** z kartami i podziałem okna. Logowanie hasłem, kluczem,
  przez agenta SSH albo kodem jednorazowym, także przez host pośredni.
- **Wygodne powroty**: sesja ma foldery startowe, polecenie po połączeniu i
  kolor, a karty z ostatniego razu czekają na kliknięcie.
- **Zapisane polecenia**, które znajdujesz i wstawiasz, a które nigdy nie
  uruchamiają się same.
- **Pliki obok terminala**: panel SFTP tego samego serwera albo dwa panele,
  lokalny i zdalny.
- **Edycja plików serwera** w programie na Twoim komputerze. SondaLink odsyła
  je po zapisaniu i pyta, jeśli zmienił je ktoś inny.
- **Porównywanie folderów**: widać, czego brakuje, co jest nowsze, a co inne.
- **Tunele**: lokalny, zdalny i SOCKS5, zapisywane w sesji.
- **Kolejka przesyłania**, która przeżywa ponowne uruchomienie: pauza,
  wznowienie i ponowienie, wiele plików naraz, a żaden Twój plik nie jest
  zastępowany, zanim jego pobieranie się zakończy.
- **FTP i FTPS** z tymi samymi panelami i tą samą kolejką.
- **Klucze serwerów i certyfikaty** są pokazywane, zanim im zaufasz, a ich
  zmiana nigdy nie jest przyjmowana po cichu.
- **Import** sesji z FileZilli, PuTTY, OpenSSH i MobaXterm.
- Interfejs po polsku i angielsku, jasny i ciemny motyw, jeden plik
  wykonywalny, bez instalatora.

## Obsługiwane protokoły

| Protokół | Stan |
|---|---|
| SSH (terminal, tunele) | Działa |
| SFTP | Działa |
| FTPS (jawny i niejawny TLS) | Działa |
| FTP | Działa, z ostrzeżeniem: hasło nie jest szyfrowane |

## Wymagania

- Windows 10 lub nowszy z Microsoft Edge WebView2 Runtime (część Windows 11
  i aktualnego Windows 10), macOS 10.15 lub nowszy albo Linux z WebKitGTK
  4.1 (`libwebkit2gtk-4.1-0` na Debianie i Ubuntu, `webkit2gtk4.1` na
  Fedorze).

## Instalacja

Pobierz plik dla swojego systemu z
[najnowszego wydania](https://github.com/Pascold/SondaLink/releases/latest)
albo [zbuduj SondaLink ze źródeł](#budowanie-ze-źródeł).

| System | Plik |
|---|---|
| Windows x86_64 | `sondalink-vX.Y.Z-windows-x86_64.exe` |
| Linux x86_64 | `sondalink-vX.Y.Z-linux-x86_64.tar.gz` |
| macOS (Apple Silicon i Intel) | `sondalink-vX.Y.Z-macos-universal.dmg` |
| macOS, aplikacja bez obrazu dysku | `sondalink-vX.Y.Z-macos-universal.app.tar.gz` |

Nie ma instalatora: umieść plik wykonywalny w dowolnym miejscu i uruchom go
(na macOS przeciągnij **SondaLink** z obrazu dysku do *Aplikacji*). Sumy
kontrolne są w `SHA256SUMS.txt`, a licencje bibliotek z programu w
`sondalink-vX.Y.Z-third-party-licenses.txt`. Każdy plik wydania ma też
podpisane poświadczenie pochodzenia (build provenance attestation), które
dowodzi, że zbudował go workflow wydań tego repozytorium. Aby sprawdzić
pobrany plik przez [GitHub CLI](https://cli.github.com/):

```sh
gh attestation verify sondalink-vX.Y.Z-windows-x86_64.exe --repo Pascold/SondaLink
```

- **Windows**: plik nie jest podpisany cyfrowo, więc SmartScreen może
  ostrzec przy pierwszym uruchomieniu (*Więcej informacji → Uruchom mimo
  to*).
- **macOS**: aplikacja nie jest notaryzowana. Po skopiowaniu usuń raz flagę
  kwarantanny: `xattr -dr com.apple.quarantine /Applications/SondaLink.app`.
- **Linux**: zainstaluj WebKitGTK 4.1 (zobacz [Wymagania](#wymagania)),
  potem `tar xzf sondalink-*.tar.gz && ./sondalink-*/sondalink`.

## Użycie

Okno ma menu, panel boczny na sesje, karty i pasek stanu. Otwiera się tam,
gdzie zostało zamknięte.

- **Sesje** to zapisane serwery w panelu bocznym, w folderach i z
  wyszukiwaniem. Nową doda *Plik → Nowa sesja*. Dwuklik albo `Enter` otwiera
  terminal, a dla serwera FTP pliki, `Shift+Enter` pliki, `F2` edytuje,
  `Delete` usuwa; reszta jest w menu prawego przycisku. Sesja z połączeniem
  *SFTP (tylko pliki)* otwiera pliki zamiast terminala, na przykład na koncie,
  które terminala nie daje.
  - *Po połączeniu* w jej formularzu: foldery serwera i tego komputera, w
    których otwierają się pliki, oraz polecenie wpisywane w każdym jej nowym
    terminalu, na przykład `tmux attach`. Czeka na znak zachęty, więc na
    pytanie serwera przy logowaniu odpowiadasz Ty. `Ctrl+C`, zanim się
    wpisze, je zatrzymuje. Jest zapisane jawnie w `config.toml`, więc bez haseł.
  - Kolor oznacza jej karty, żeby nie pomylić serwera produkcyjnego z
    testowym.
- **Karty z ostatniego razu** wracają po uruchomieniu SondaLink, dla
  zapisanych sesji i z ich folderami. Każda łączy się dopiero po kliknięciu
  *Połącz*. Można to wyłączyć w ustawieniach.
- **Szybkie połączenie** na karcie startowej otwiera terminal na
  `użytkownik@serwer`, `użytkownik@serwer:port` albo
  `ssh://użytkownik@serwer` bez zapisywania sesji, a dla
  `sftp://użytkownik@serwer/folder`, `ftps://` (`ftps://użytkownik@serwer:990`
  to niejawny TLS) i `ftp://` same pliki. Hasło z adresu jest użyte raz i
  nigdzie nie zostaje.
- **Serwery FTP** otwierają się w karcie z dwoma panelami i korzystają z tej
  samej kolejki. Zwykły wybór to *FTP z TLS (jawny)*; SondaLink nigdy sam nie
  przechodzi na połączenie bez szyfrowania. Gdy na starym serwerze nazwy
  wyglądają źle, wybierz w sesji ich kodowanie: Windows-1250 albo ISO-8859-2.
- **Terminale** otwierają się w kartach. *Terminal → Podziel* stawia obok
  drugi, na tym samym połączeniu, więc logujesz się raz. Po zerwaniu
  połączenia ekran zostaje, a `Enter` łączy ponownie.
- **Pliki** serwera są obok jego terminala, na tym samym połączeniu
  (`Ctrl+Shift+E` je chowa). *Otwórz pliki* w menu sesji otwiera kartę z tym
  komputerem po lewej i serwerem po prawej.
  - `Enter` otwiera folder, `Backspace` idzie wyżej, `Alt+←` i `Alt+→`
    wstecz i dalej, `F5` odświeża, `F2` zmienia nazwę, `Delete` usuwa.
    `Ctrl+L` pozwala wpisać ścieżkę, `Ctrl+F` filtruje, litery przechodzą do
    nazwy.
  - Pliki serwera są usuwane trwale, a pliki tego komputera trafiają do
    Kosza. SondaLink zawsze pyta i podaje, ile tego jest.
  - Gwiazdka to zakładki: dla serwera zapisują się w sesji, dla tego
    komputera w ustawieniach.
  - *Idź do folderu terminala* wymaga powłoki, która podaje swój folder. Jeśli
    Twoja tego nie robi, SondaLink pokaże linię, która to ustawia; nigdy nie
    uruchamia jej sam.
  - Przeciągnięcie plików na folder w tym samym panelu przenosi je tam, po
    pytaniu.
- **Przesyłanie**: przeciągnij pliki z jednego panelu do drugiego albo z
  systemu do okna; upuszczone na folder trafią do niego. Bez przeciągania
  robią to `Enter`, dwuklik na pliku i przycisk ze strzałką. Obok terminala
  *Pobierz…* pyta o folder, a *Nowy → Wyślij pliki…* o pliki.
  - Kolejka jest na dole okna (`Ctrl+Shift+J`): to, co czeka, co się nie
    udało i co jest zakończone. Można wstrzymać jeden plik albo wszystko;
    `Alt+↑` i `Alt+↓` zmieniają kolejność, `Delete` anuluje.
  - Gdy plik już istnieje, SondaLink pyta: nadpisać, tylko gdy nowszy albo ma
    inny rozmiar, dokończyć, zachować oba czy pominąć, dla jednego albo dla
    wszystkich. Pozostałe pliki idą w tym czasie dalej.
  - Zerwane połączenie wraca samo, a plik jest kontynuowany od miejsca
    przerwania, jeśli się nie zmienił. Kolejka zostaje po zamknięciu
    SondaLink; następnym razem czeka, aż ją wznowisz.
  - Pobierany plik powstaje jako `.part` i zastępuje stary dopiero, gdy jest
    kompletny. Wysyłanie pisze wprost do pliku na serwerze, więc przerwane
    zostawia go niepełnym, dopóki nie zostanie dokończone.
  - Dowiązania do folderów są pomijane.
- **Edycja**: `F4` albo *Edytuj* na pliku serwera otwiera jego kopię w
  programie na tym komputerze. Gdy ją tam zapiszesz, SondaLink zaproponuje
  wysłanie; zaznaczona opcja wysyła ten plik po każdym zapisie.
  - Jeśli plik na serwerze zmienił się od otwarcia, SondaLink pyta: nadpisać
    go, zapisać Twój pod nową nazwą czy zdecydować później.
  - *Widok → Pliki otwarte w innych programach* pokazuje kopie. Te z
    niewysłanymi zmianami zostają na tym komputerze po zamknięciu SondaLink;
    następnym razem można je otworzyć albo pokazać w folderze.
  - Dokumenty i obrazy otwierają się w swoim zwykłym programie. Wszystko inne,
    także skrypty, otwiera edytor tekstu systemu albo wybrany w ustawieniach i
    nigdy nie jest to uruchamiane.
- **Porównywanie folderów** (`Ctrl+Shift+K` w karcie z dwoma panelami)
  oznacza to, co jest tylko po jednej stronie, nowsze, starsze albo ma inny
  rozmiar. *Zaznacz brakujące i nowsze* przygotowuje to do przesłania.
  Porównywane są tylko dwa otwarte foldery, bez podfolderów i bez zawartości
  plików.
- **Tunele** (`Ctrl+Shift+U`) są zapisywane w sesji i zostają otwarte, dopóki
  ich nie zatrzymasz albo nie zakończysz programu.
  - *Lokalny*: port tutaj prowadzi do miejsca, do którego dociera serwer, na
    przykład do bazy danych, która nasłuchuje tylko tam. *Zdalny*: port serwera
    prowadzi do miejsca, do którego dociera ten komputer. *SOCKS5*: proxy dla
    programów tutaj, które łączy z serwera.
  - Nasłuchują na `127.0.0.1`, więc nikt inny z nich nie skorzysta. Przy innym
    adresie SondaLink pokazuje ostrzeżenie. Tunel zdalny dostępny dla innych
    wymaga też `GatewayPorts` na serwerze.
- **Host pośredni**: wybierz w formularzu sesji inną zapisaną sesję, a każde
  połączenie pójdzie przez jej serwer. Może ona mieć własny host pośredni. Gdy
  tamtej sesji już nie ma, SondaLink nie połączy się zamiast tego bezpośrednio.
- **Kopiowanie i wklejanie**: `Ctrl+Shift+C` i `Ctrl+Shift+V` albo prawy
  przycisk myszy; w programie, który używa myszy, przytrzymaj `Shift`.
  SondaLink pyta przed wklejeniem kilku wierszy, które powłoka uruchomiłaby
  od razu.
- **Zapisane polecenia** (`Ctrl+Shift+S` albo menu *Terminal*): wpisz
  kawałek, żeby znaleźć, `Enter` wstawia polecenie do terminala, a uruchamia
  je dopiero `Enter` w terminalu. Przy kilku wierszach SondaLink pyta jak
  przy każdym wklejaniu. One też są zapisane jawnie w `config.toml`.
- **Linki** w terminalu otwiera `Ctrl`+kliknięcie, tylko `http` i `https`.
- **Logowanie**: hasłem, plikiem klucza (OpenSSH, PEM albo PuTTY `.ppk`),
  przez agenta SSH albo odpowiedziami na pytania serwera, na przykład o kod
  jednorazowy. Serwer może wymagać dwóch metod naraz.
- **Hasła** zapisuje tylko systemowy magazyn haseł i tylko wtedy, gdy
  zaznaczysz tę opcję. Bez tego SondaLink pyta przy każdym połączeniu.
- **Klucze serwerów**: pierwsze połączenie pokazuje odcisk klucza serwera i
  pyta, czy mu ufasz. Gdy klucz się zmieni, SondaLink odmawia połączenia i
  pokazuje oba odciski.
- **Certyfikaty** serwerów FTPS są sprawdzane jak na stronach WWW. Gdy któryś
  nie przejdzie, SondaLink podaje powód, pokazuje odcisk i może zaufać tylko
  temu jednemu certyfikatowi dla tego serwera. Zmiana certyfikatu pyta
  ponownie.
- **Import z innego programu** (menu *Plik* albo karta startowa): SondaLink
  pokazuje sesje z FileZilli, PuTTY, OpenSSH i MobaXterm, a Ty zaznaczasz te,
  które chcesz. Te, które już masz, są oznaczone. Hosty pośrednie i tunele
  przechodzą razem z sesjami. Hasła mogą przyjść tylko z FileZilli, tylko gdy
  zaznaczysz tę opcję, i trafiają prosto do systemowego magazynu haseł. Zobacz
  [niżej](#co-czyta-import).
- **Eksport i import** (menu *Plik*): ustawienia i sesje w jednym pliku, bez
  haseł. Import dodaje sesje i zapisane polecenia do tych, które już są.
  Pomija polecenia, które sesje wpisują po połączeniu, bo plik może być od
  kogoś innego.
- **Ustawienia** (*Plik → Ustawienia*): język, motyw (jasny, ciemny albo
  systemowy), edytor tekstu, czcionka i kolory terminali, liczba połączeń i
  limity prędkości przesyłania, wszystkie skróty klawiszowe, to, czy
  wracają karty z ostatniego razu, oraz to, czy szukać nowych wersji. Zmiana działa i zapisuje się od razu.
- **Nowe wersje**: gdy jakaś jest, jej numer pojawia się na pasku stanu i
  otwiera stronę pobierania. SondaLink sam niczego nie pobiera ani nie
  instaluje.
- **Dziennik programu** (*Pomoc → Dziennik programu*): ostrzeżenia i błędy od
  uruchomienia, przydatne w zgłoszeniach. Obok zostaje dziennik z
  poprzedniego uruchomienia.

| Skrót | Działanie |
|---|---|
| `Ctrl+Shift+N` | Nowa sesja |
| `Ctrl+Shift+T` | Otwórz kartę startową |
| `Ctrl+Shift+W` | Zamknij kartę |
| `Ctrl+Tab`, `Ctrl+Shift+Tab` | Następna lub poprzednia karta |
| `Ctrl+1` … `Ctrl+8`, `Ctrl+9` | Karta 1 do 8, ostatnia karta |
| `Ctrl+Shift+C`, `Ctrl+Shift+V` | Kopiuj z terminala, wklej do niego |
| `Ctrl+Shift+F` | Znajdź w terminalu |
| `Ctrl+Shift+D`, `Ctrl+Shift+O` | Podziel terminal, przejdź do drugiego |
| `Ctrl+Shift+S` | Zapisane polecenia |
| `Ctrl+Shift+E` | Pokaż lub ukryj pliki obok terminala |
| `Ctrl+Shift+J` | Pokaż lub ukryj kolejkę przesyłania |
| `Ctrl+Shift+K` | Porównaj foldery w karcie z plikami |
| `Ctrl+Shift+U` | Tunele |
| `F4` | Edytuj zaznaczony plik serwera |
| `Ctrl+Shift+B` | Pokaż lub ukryj panel boczny |
| `Ctrl+,` | Ustawienia |
| `Ctrl+Shift+Q` | Zakończ |

Na macOS zamiast `Ctrl` jest `Cmd`.

### Gdzie są moje pliki?

| System | Folder danych |
|---|---|
| Windows | `%APPDATA%\SondaLink\config` |
| macOS | `~/Library/Application Support/SondaLink` |
| Linux | `~/.config/sondalink` |

| Plik | Zawartość |
|---|---|
| `config.toml` | Ustawienia, sesje, zakładki i zapisane polecenia, bez haseł |
| `config.toml.bak` | Kopia ustawień, których nie udało się odczytać |
| `known_hosts.toml` | Serwery, którym ufasz, z odciskami kluczy i certyfikatów |
| `queue.json` | Niezakończone przesyłanie: nazwy, foldery i serwery, bez haseł |
| `queue.lock` | Pusty; pilnuje, żeby drugi SondaLink nie używał tej samej kolejki |
| `queue.broken.json` | Kolejka, której nie udało się odczytać |
| `edits/` | Kopie plików serwerów otwartych w innych programach, każda w folderze z `edit.json` (skąd jest, bez haseł) i pustym `lock`. Kopie bez niewysłanych zmian znikają przy starcie SondaLink |
| `window.toml` | Rozmiar i położenie okna |
| `sondalink.log`, `sondalink.old.log` | Dziennik tego i poprzedniego uruchomienia |

Aby trzymać te pliki gdzie indziej, na przykład na pendrivie, ustaw zmienną
środowiskową `SONDALINK_HOME` na wybrany folder.

Hasła są w magazynie systemu, jako wpisy `SondaLink`: w Menedżerze
poświadczeń Windows, w pęku kluczy macOS albo w Secret Service na Linuksie.
Usunięcie sesji usuwa też jej hasło.

Web view ma własny folder, w nim szerokość panelu bocznego, wysokość kolejki,
zwinięte foldery sesji, wygląd paneli plików, ostatni folder tego komputera oraz
otwarte karty zapisanych sesji z ich folderami:

| System | Folder web view |
|---|---|
| Windows | `%LOCALAPPDATA%\io.github.pascold.sondalink` |
| macOS | `~/Library/WebKit/io.github.pascold.sondalink` |
| Linux | `~/.local/share/io.github.pascold.sondalink` |

### Co czyta import

Tylko po wybraniu *Pokaż sesje* albo pliku, i niczego nie zmienia:

| Program | Skąd | Co zostaje |
|---|---|---|
| FileZilla | `sitemanager.xml` w folderze jej ustawień albo plik przez nią wyeksportowany | Magazyny w chmurze; hasła zamknięte hasłem głównym |
| PuTTY | `HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions`; na Linuksie i macOS `~/.config/putty/sessions` albo `~/.putty/sessions` | Telnet, port szeregowy i połączenia surowe oraz proxy inne niż SSH |
| OpenSSH | `~/.ssh/config` i pliki, które dołącza, albo wskazany plik | Wzorce takie jak `Host *.lan`: ich wartości działają, ale same nie są sesjami; polecenia w `ProxyCommand` inne niż `ssh`; `Match exec`, które uruchamia program |
| MobaXterm | `%APPDATA%\MobaXterm\MobaXterm.ini` albo wyeksportowany plik `.mxtsessions` | Hasła, RDP, VNC i inne rodzaje oraz proxy inne niż SSH |

Żeby wiedzieć, czy jest co importować, to okno sprawdza, czy te miejsca
istnieją. Dla hostów OpenSSH bez `IdentityFile` sprawdza też, który ze zwykłych
kluczy w `~/.ssh` istnieje. Samych kluczy nie czyta.

FileZilla potrafi używać FTP z TLS „jeśli jest dostępne”. SondaLink bez TLS nie
łączy się dalej, więc taka sesja go wymaga.

### Co wysyła SondaLink

SondaLink nie ma telemetrii, kont ani własnego serwera. Łączy się z serwerami,
które podasz, na Twoje polecenie, z agentem SSH na Twoim komputerze oraz z
GitHubem, żeby sprawdzić, czy jest nowa wersja. Przesyłanie ma własne
połączenia z tymi samymi serwerami, dwa, jeśli tego nie zmienisz. Przy hoście
pośrednim każde z tych połączeń idzie przez osobne połączenie z tym hostem.
Otwarty tunel przekazuje to, co programy wyślą na jego port. Linki z menu
otwierają się w przeglądarce.

Żeby znaleźć nową wersję, SondaLink pyta `api.github.com` o numer najnowszego
wydania, przy starcie i raz na dobę. GitHub widzi Twój adres IP i wersję
SondaLink (zobacz jego
[zasady prywatności](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement)),
a nic o Tobie, Twoich serwerach ani plikach. Wyłączysz to w *Plik →
Ustawienia → Ogólne*.

W systemie Windows okno rysuje Microsoft Edge WebView2, część systemu, która
może wysyłać
[dane diagnostyczne do Microsoftu](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/data-privacy),
zgodnie z ustawieniami prywatności Windows.

## FAQ / Rozwiązywanie problemów

**Linux: okno się nie otwiera** — SondaLink potrzebuje WebKitGTK 4.1:
`sudo apt install libwebkit2gtk-4.1-0` na Debianie i Ubuntu, `sudo dnf
install webkit2gtk4.1` na Fedorze.

**Windows: okno zostaje puste** — brakuje Microsoft Edge WebView2 Runtime
albo jest uszkodzony. Zainstaluj go od Microsoftu (środowisko „Evergreen”).

**Linux: hasła nie da się zapisać** — potrzebna jest usługa Secret Service,
na przykład GNOME Keyring albo KWallet. Bez niej SondaLink pyta o hasło przy
każdym połączeniu.

**Klucz serwera się zmienił** — zapytaj właściciela serwera, czy go wymienił,
na przykład po ponownej instalacji. Dopiero wtedy wybierz *Zapomnij stary
klucz*.

**Serwer nie szyfruje FTP** — zapytaj jego właściciela o FTPS albo SFTP;
wiele hostingów ma je pod innym portem lub adresem. *FTP bez szyfrowania* w
sesji to ostateczność: każdy po drodze może odczytać hasło i pliki.

**Tunel nie otwiera portu** — używa go już inny program tutaj albo, przy
tunelu zdalnym, na serwerze. Wybierz inny numer. Porty poniżej 1024 często
wymagają uprawnień administratora.

**tmux albo vim nie kopiuje do mojego schowka** — domyślnie jest to
wyłączone, bo mógłby to zrobić każdy program na serwerze. Włącz to w
*Ustawienia → Terminal*.

## Budowanie ze źródeł

```sh
git clone https://github.com/Pascold/SondaLink.git
cd SondaLink
npm ci
npm run tauri build
```

Plik wynikowy to `target/release/sondalink` (`sondalink.exe` na Windows), z
interfejsem w środku; na macOS build tworzy też `SondaLink.app` i obraz
dysku. Wymagany jest Rust 1.95 lub nowszy i Node.js 20.19 lub nowszy. Na
Linuksie najpierw zainstaluj `libwebkit2gtk-4.1-dev librsvg2-dev`.

Workspace ma takie crate'y:

| Crate | Przeznaczenie |
|---|---|
| `sondalink-core` | Wszystko poza interfejsem i protokołami |
| `sondalink-ssh` | SSH: połączenia, terminale, SFTP i tunele |
| `sondalink-ftp` | FTP i FTPS |
| `sondalink` | Aplikacja desktopowa (`src-tauri/`): cienka warstwa komend [Tauri 2](https://tauri.app) nad `sondalink-core`; jej interfejs jest w `ui/` (React, TypeScript, Tailwind CSS) |

## Rozwój

Testy nie potrzebują serwera: `npm run build`, potem
`cargo test --workspace`. Część testów działa na prawdziwych serwerach
SSH i FTP w kontenerach. Zobacz [CONTRIBUTING.md](CONTRIBUTING.md).

## Plany

- [x] Repozytorium, CI i workflow wydań
- [x] Główne okno: menu, karty, ustawienia (język, motyw)
- [x] Menedżer sesji z hasłami w systemowym magazynie haseł, logowanie SSH
- [x] Terminal
- [x] Pliki SFTP w dwóch panelach i obok terminala
- [x] Silnik przesyłania i kolejka
- [x] FTP i FTPS
- [x] Edycja plików na serwerze, tunele, host pośredni, porównywanie folderów
- [x] Import z FileZilli, PuTTY, OpenSSH i MobaXterm
- [x] Pierwsze wydanie `v0.1.0`
- [x] Foldery startowe, polecenia, kolory, karty z ostatniego razu

Później: S3.

## Współtworzenie

Zobacz [CONTRIBUTING.md](CONTRIBUTING.md) i
[Kodeks postępowania](CODE_OF_CONDUCT.md). Problemy bezpieczeństwa:
[SECURITY.md](SECURITY.md).

## Licencja

Do wyboru jedna z licencji:

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- licencja MIT ([LICENSE-MIT](LICENSE-MIT))

### Zasoby zewnętrzne i znaki towarowe

Części zewnętrzne są wymienione w [ATTRIBUTIONS.md](ATTRIBUTIONS.md).
FileZilla, PuTTY, OpenSSH i MobaXterm to nazwy ich właścicieli. SondaLink
jest osobnym projektem, niepowiązanym z nimi i przez nie niewspieranym.
