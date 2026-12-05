# Notesimple

A handwritten notes & PDF annotation app for Android and iOS.

> 🏆 This project was built for the **Kotlin Multiplatform Contest**.

## Table of Contents

* [Motivation](#motivation)
* [Demo](#demo)
* [Features](#features)
* [How It Works](#how-it-works)
* [Tech Stack](#tech-stack)
* [Project Structure](#project-structure)
* [Requirements](#requirements)
* [Build & Run](#build--run)
* [Notes](#notes)
* [Attribution](#attribution)
* [License](#license)

Notesimple is a **Kotlin Multiplatform (KMP)** app for **handwriting notes** and **annotating PDFs**.

It runs on **Android** and **iOS**. The UI is shared with **Compose Multiplatform**, the ink canvas is native on each
platform, and a shared **Rust core** handles the document model, storage, ink geometry, and PDF rendering and export.

---

## Motivation

Most note-taking apps with good pen input are tied to one platform, a subscription, or a cloud account. Notesimple is
**local-first**: your notebooks live on your device, there is no sign-in, and nothing leaves the device unless you
export or share it.

---

## Demo

TODO: add Android and iOS demos

---

## Features

* **Cross-platform**: Android and iOS from one Kotlin codebase
* **Low-latency ink**: pen and highlighter with pressure, front-buffered rendering on Android, 120 Hz on ProMotion iPads
* **Palm-friendly**: by default only the stylus draws, and fingers pan and zoom
* **Editing tools**: eraser, lasso select, move, recolor, copy and paste, undo and redo
* **PDF annotation**: import PDFs (including password-protected ones) and export with your ink
* **Paper templates**: blank, ruled, grid, dotted and Cornell, in common paper sizes (Letter by default)
* **Library**: search, favorites, duplicate, rename, and a trash you can restore from

---

## How It Works

1. **Shared UI (Compose Multiplatform)**
   The library, dialogs, toolbars and menus are one Compose codebase with a custom design system.

2. **Native canvas**
   Ink is drawn by a platform view: an Android `View` with a front-buffered `SurfaceView` overlay, and an iOS `UIView`
   driven by `CADisplayLink`.

3. **Canvas engine (Kotlin)**
   A shared `CanvasEngine` handles zoom, scroll, flings, and page layout, and caches rendered page tiles.

4. **Rust core over FFI**
   The core (`core/`) stores notebooks in SQLite, builds stroke outlines, renders tiles with tiny-skia and PDFium, and
   writes PDF exports. Android calls it over JNI and iOS over a C header through cinterop.

---

## Tech Stack

* **Kotlin Multiplatform** with **Coroutines & Flow**
* **Compose Multiplatform** and Material 3 (heavily restyled)
* **Metro** for dependency injection
* **kotlinx.serialization** for the core's JSON API
* **Rust**: rusqlite, tiny-skia, pdfium-render
* **PDFium**: prebuilt binaries from [bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries),
  checksum-pinned

---

## Project Structure

| Module        | What it contains                                                               |
|---------------|--------------------------------------------------------------------------------|
| `androidApp`  | Android entry point (`MainActivity`), launcher icons, Rust build task          |
| `iosApp`      | Xcode project, SwiftUI entry point, build scripts for the Rust core and PDFium |
| `sharedUI`    | Compose screens and design system, plus the native ink canvas views            |
| `sharedLogic` | View models, canvas engine, tile cache, and the Kotlin bindings to the core    |
| `core`        | Rust core: document model, storage, ink geometry, rendering, PDF export        |
| `scripts`     | `fetch-pdfium.sh`, which downloads and verifies PDFium                         |

---

## Requirements

* **JDK 17+**
* **Android Studio** with the Android SDK and NDK (for Android)
* **Xcode 16+** on macOS (for iOS, deployment target iOS 17)
* **Rust** via [rustup](https://rustup.rs), with these targets:

  ```bash
  rustup target add aarch64-linux-android x86_64-linux-android aarch64-apple-ios aarch64-apple-ios-sim
  cargo install cargo-ndk
  ```

---

## Build & Run

> PDFium is downloaded on the first build. To fetch it yourself, run `./scripts/fetch-pdfium.sh`.

### Android

The Gradle build compiles the Rust core with `cargo-ndk` before packaging.

Install a debug build on a connected device or emulator:

```bash
./gradlew :androidApp:installDebug
```

Build a debug APK only:

```bash
./gradlew :androidApp:assembleDebug
```

### iOS

1. Open `iosApp/iosApp.xcodeproj` in Xcode
2. Pick a simulator or a connected device
3. Press **Run**

Xcode build phases compile the Rust core and embed PDFium. Use the **Release** configuration to judge performance,
because Kotlin/Native debug builds are much slower.

### Tests

```bash
cargo test --manifest-path core/Cargo.toml
```

---

## Notes

* All data stays **on the device**. There is no cloud, no account, and no analytics.
* Search in the library matches notebook titles, tags and folders.
* If the PDF engine can't load on a device, export falls back to page images, and the app tells you.

---

## Attribution

App icon: <a href="https://www.flaticon.com/free-icons/pencil" title="pencil icons">Pencil icons created by
Sympnoiaicon - Flaticon</a>

---

## License

[Apache License 2.0](LICENSE)
