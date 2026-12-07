# Notesimple

<img src="iosApp/iosApp/Assets.xcassets/AppIcon.appiconset/AppIcon-1024.png" alt="app icon" width="256" />

A handwritten notes and PDF annotation app for Android and iOS.

This app uses Kotlin Multiplatform for shared business logic, Compose Multiplatform for shared UI, native canvases for
pen input, and a Rust core for the document model, storage, ink geometry, and PDF rendering and export.

> 🏆 Built for the **[Kotlin Multiplatform Contest](https://kotlinconf.com/contest/)**.

## Table of Contents

* [Motivation](#motivation)
* [Demo](#demo)
* [Features](#features)
* [How It Works](#how-it-works)
* [Architecture](#architecture)
* [Tech Stack](#tech-stack)
* [Project Structure](#project-structure)
* [Development Setup](#development-setup)
* [Build & Run](#build--run)
* [AI Usage](#ai-usage)
* [Attribution](#attribution)
* [License](#license)

## Motivation

I wanted to build a high-quality, local-first app for handwritten notes and PDF annotation with no subscription. I also
wanted to explore the tradeoffs for sharing code in Kotlin Multiplatform and Rust. Kotlin Multiplatform lets both apps
share the UI and canvas behavior, and Rust gives them one native engine for latency-sensitive ink and PDF rendering.

## Demo

### Android demo

https://github.com/user-attachments/assets/73577b64-361e-49da-bbb1-87934be1b111

### iOS demo

https://github.com/user-attachments/assets/7b76502b-d65b-4ffe-a1e4-3f1456809c56

## Features

* **Cross-platform**: Android and iOS from one Kotlin codebase
* **Low-latency ink**: pen and highlighter with pressure, front-buffered rendering on Android, 120 Hz on ProMotion iPads
* **Palm-friendly**: by default only the stylus draws, and fingers pan and zoom
* **Editing tools**: eraser, lasso select, move, copy and paste, undo and redo
* **PDF annotation**: import PDFs and export with your annotations as a PDF
* **Paper templates**: blank, ruled, grid, dotted and Cornell, in common paper sizes
* **Library**: search by title, favorites, duplicate, rename, and a trash you can restore from
* **Private**: all data stays on the device, with no cloud, no account and no analytics

## How It Works

1. **Shared UI (Compose Multiplatform)**: The library, dialogs, toolbars and menus are one Compose codebase with a
   custom design system.

2. **Native canvas**: Ink is drawn by a platform view: an Android `View` with a front-buffered `SurfaceView` overlay,
   and an iOS `UIView` driven by `CADisplayLink`.

3. **Canvas engine (Kotlin)**: A shared `CanvasEngine` handles zoom, scroll, flings, and page layout, and caches
   rendered page tiles.

4. The **Rust core** (`core/`) gives both platforms one native implementation for latency-sensitive stroke geometry
   and tile rendering, while reusing tiny-skia, PDFium, and rusqlite. It also saves notebook files and journals,
   indexes the library in SQLite, and exports PDFs.

5. **Kotlin Multiplatform** gives the app one Kotlin API for the core through `expect`/`actual` bindings. Android
   uses JNI and iOS uses a C header through Kotlin/Native cinterop, while JSON serialization and error handling
   live in the shared Kotlin wrapper.

## Architecture

```mermaid
flowchart TD
    accTitle: Notesimple architecture
    accDescr: Android and iOS host shared Compose screens and native ink views. Shared Kotlin logic calls the Rust core through JNI on Android and C interop on iOS. Rust manages on-device storage, ink geometry, rendering, and PDF export.
    android["Android app"] --> screens
    ios["iOS app"] --> screens

    subgraph ui [":shared:ui"]
        screens["Compose Multiplatform screens"]
        screens --> androidInk["Android ink view"]
        screens --> iosInk["iOS ink view"]
    end

    subgraph common [":shared:common"]
        models["Library and notebook state"]
        engine["Canvas: pen input, zoom, and page tiles"]
    end

    subgraph kotlinCore [":shared:core"]
        bindings["Kotlin API and native bindings"]
    end

    screens --> models
    screens --> engine
    androidInk <--> engine
    iosInk <--> engine
    models --> bindings
    engine --> bindings
    bindings -->|Android JNI| rust["Rust core: document model, ink geometry, rendering, PDF export"]
    bindings -->|iOS C interop| rust
    rust --> storage["On-device storage: notebook files, journals, and SQLite library index"]
```

## Tech Stack

* **[Kotlin Multiplatform](https://kotlinlang.org/multiplatform/)** with
  **[Coroutines & Flow](https://github.com/Kotlin/kotlinx.coroutines)**
* **[Compose Multiplatform](https://kotlinlang.org/compose-multiplatform/)** and
  [Material 3](https://kotlinlang.org/api/compose-multiplatform/material3/)
* **[Metro](https://github.com/ZacSweers/metro)** for dependency injection
* **[kotlinx.serialization](https://github.com/Kotlin/kotlinx.serialization)** for the core's JSON API
* **[Rust](https://rust-lang.org/)** with [rusqlite](https://github.com/rusqlite/rusqlite),
  [tiny-skia](https://github.com/linebender/tiny-skia), and [pdfium-render](https://github.com/ajrcarey/pdfium-render)
* **[PDFium](https://pdfium.googlesource.com/pdfium/)** with checksum-pinned prebuilt binaries from
  [bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries)

## Project Structure

| Module           | What it contains                                                               |
|------------------|--------------------------------------------------------------------------------|
| `:androidApp`    | Android entry point (`MainActivity`), launcher icons, Rust build task          |
| `iosApp`         | Xcode project, SwiftUI entry point, build scripts for the Rust core and PDFium |
| `:shared:ui`     | Compose screens, design system, and native ink canvas views                    |
| `:shared:common` | View models, app dependency graph, notebook session, canvas engine, tile cache |
| `:shared:core`   | Typed Kotlin API, Rust data models, Android JNI and iOS C interop bindings     |
| `core/`          | Rust document model, storage, ink geometry, rendering, and PDF export          |
| `scripts`        | `fetch-pdfium.sh`, which downloads and verifies PDFium                         |

## Development Setup

* **macOS**
* **Xcode 26+** (for iOS, deployment target iOS 17)
* **Android Studio Quail 2 (2026.1.2)+** with the Android SDK and NDK (for Android)
* **JDK 17+**
* **Rust 1.89+** via [rustup](https://rustup.rs)

Install the Rust targets and `cargo-ndk` once before your first build:

```bash
rustup target add aarch64-linux-android x86_64-linux-android aarch64-apple-ios aarch64-apple-ios-sim
cargo install cargo-ndk
```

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

Xcode build phases compile the Rust core, embed PDFium, and build the `NotesimpleKit` framework from `:shared:ui`.
Use the **Release** configuration to judge performance, because Kotlin/Native debug builds are much slower.

### Rust core

Run these from the repository root to work on the Rust core directly. Gradle and Xcode build the core for their
respective platforms as part of the app build.

```bash
# Check compilation without building binaries
cargo check --manifest-path core/Cargo.toml

# Build an optimized library for the host machine
cargo build --release --manifest-path core/Cargo.toml

# Run the Rust tests
cargo test --manifest-path core/Cargo.toml

# Clear generated artifacts in core/target
cargo clean --manifest-path core/Cargo.toml --target-dir core/target
```

The PDF end-to-end test requires `NOTESIMPLE_PDFIUM` to point to a host PDFium library. On Apple Silicon Macs, run:

```bash
./scripts/fetch-pdfium.sh
NOTESIMPLE_PDFIUM="$PWD/third_party/pdfium/mac-arm64/lib/libpdfium.dylib" \
  cargo test --manifest-path core/Cargo.toml --test pdf_e2e
```

### Kotlin formatting

Android Studio and IntelliJ install the pre-commit hook during Gradle sync. For a command-line checkout, run
`./scripts/install-git-hooks.sh` from the repository root. The hook runs `ktlintCheck` before each commit.

```bash
./gradlew ktlintFormat
./gradlew ktlintCheck
```

### Try it

1. Tap **New**, then **Create** to make a notebook, or the **PDF** icon to import and annotate a PDF
2. Write with the pen, then switch to the highlighter (tap the active tool again to hide its options)
3. Erase a stroke, then lasso some ink, drag it, and tap **Done**
4. Pinch to zoom, then use **Undo** and **Redo**
5. Tap the **share** icon (top right) to share the notebook as a PDF

On a device without a stylus, turn on the finger button (after the divider) to draw with your finger.

## AI Usage

I used agentic coding tools as a development assistant, mainly to implement features and to learn areas outside my
experience, such as some Kotlin Multiplatform APIs, Xcode and iOS tooling, and Rust programming.

The product idea, architecture, and system design are my own, including the Kotlin/Rust boundary, the module structure,
and the feature scope. I used AI to write code against those decisions, then reviewed the code and tested the results
by hand.

## Attribution

App icon: <a href="https://www.flaticon.com/free-icons/pencil" title="pencil icons">Pencil icons created by
Sympnoiaicon - Flaticon</a>

## License

[Apache License 2.0](LICENSE)
