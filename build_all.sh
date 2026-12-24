#!/bin/bash

set -e

echo "============================================"
echo "  CapyDeploy - Build All (Linux)"
echo "============================================"
echo

# Colors
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
NC='\033[0m'

# Project root
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT_DIR"

# Parse arguments
SKIP_DEPS=0
PARALLEL=0

while [[ $# -gt 0 ]]; do
    case $1 in
        --skip-deps)
            SKIP_DEPS=1
            shift
            ;;
        --parallel|-p)
            PARALLEL=1
            shift
            ;;
        --help|-h)
            echo "Usage: ./build_all.sh [options]"
            echo
            echo "Options:"
            echo "  --skip-deps       Skip frontend dependency installation"
            echo "  --parallel, -p    Build components in parallel (faster but messy output)"
            echo "  --help, -h        Show this help message"
            echo
            echo "Builds:"
            echo "  - Hub (Tauri + Rust)"
            echo "  - Desktop Agent (Tauri + Rust)"
            echo "  - Decky Plugin (TypeScript + Python)"
            echo
            echo "Output: dist/"
            exit 0
            ;;
        *)
            echo -e "${RED}[ERROR]${NC} Unknown option: $1"
            exit 1
            ;;
    esac
done

DIST_DIR="$ROOT_DIR/dist"
TOOLS_DIR="$ROOT_DIR/.tools"

# Track results
declare -A RESULTS

# ============================================
# Helper: generate AppImage
# ============================================
# Usage: generate_appimage <binary_name> <display_name> <icon_path> <appimage_name> <desktop_id>
generate_appimage() {
    local binary_name="$1"
    local display_name="$2"
    local icon_path="$3"
    local appimage_name="$4"
    local desktop_id="$5"

    local appimage_dir="$DIST_DIR/appimage"
    local appdir="$appimage_dir/${desktop_id}.AppDir"

    # Determine arch
    local arch
    arch=$(uname -m)
    local appimage_arch
    case $arch in
        x86_64)  appimage_arch="x86_64" ;;
        aarch64) appimage_arch="aarch64" ;;
        *)
            echo -e "  ${YELLOW}[WARN]${NC} Unsupported architecture for AppImage: $arch"
            return 1
            ;;
    esac

    # Download appimagetool if needed
    local appimagetool="$TOOLS_DIR/appimagetool-$appimage_arch.AppImage"
    if [ ! -f "$appimagetool" ]; then
        echo "  Downloading appimagetool..."
        mkdir -p "$TOOLS_DIR"
        curl -L -o "$appimagetool" \
            "https://github.com/AppImage/AppImageKit/releases/download/continuous/appimagetool-$appimage_arch.AppImage"
        chmod +x "$appimagetool"
        echo -e "  ${GREEN}Downloaded${NC}"
    fi

    # Download linuxdeploy if needed (for bundling shared libraries)
    local linuxdeploy="$TOOLS_DIR/linuxdeploy-$appimage_arch.AppImage"
    if [ ! -f "$linuxdeploy" ]; then
        echo "  Downloading linuxdeploy..."
        mkdir -p "$TOOLS_DIR"
        curl -L -o "$linuxdeploy" \
            "https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-$appimage_arch.AppImage"
        chmod +x "$linuxdeploy"
        echo -e "  ${GREEN}Downloaded${NC}"
    fi

    # Create AppDir
    rm -rf "$appdir"
    mkdir -p "$appdir/usr/bin"

    # Copy binary
    cp "$DIST_DIR/linux/$binary_name" "$appdir/usr/bin/"

    # Copy icon
    if [ -f "$ROOT_DIR/$icon_path" ]; then
        cp "$ROOT_DIR/$icon_path" "$appdir/$desktop_id.png"
    else
        echo -e "  ${YELLOW}[WARN]${NC} Icon not found: $icon_path"
    fi

    # Create .desktop file
    cat > "$appdir/$desktop_id.desktop" << DESKTOP
[Desktop Entry]
Name=$display_name
Comment=Deploy games to Steam Deck and Linux devices
Exec=$binary_name
Icon=$desktop_id
StartupWMClass=$desktop_id
Type=Application
Categories=Game;Development;
Terminal=false
DESKTOP

    # Bundle shared libraries with linuxdeploy
    echo "  Bundling shared libraries..."
    APPIMAGE_EXTRACT_AND_RUN=1 "$linuxdeploy" \
        --appdir "$appdir" \
        --executable "$appdir/usr/bin/$binary_name" \
        --desktop-file "$appdir/$desktop_id.desktop" \
        --icon-file "$appdir/$desktop_id.png"

    # Bundle WebKit helper processes and patch hardcoded paths
    # WebKit hardcodes the helper path at compile time and WEBKIT_EXEC_PATH
    # only works in developer builds. We must binary-patch the .so to use
    # relative paths (././ instead of /usr) and cd to AppDir before exec.
    local webkit_hardcoded
    webkit_hardcoded=$(strings "$appdir/usr/lib/libwebkit2gtk-4.1.so.0" 2>/dev/null | grep -m1 '/webkit2gtk-4.1$')
    local webkit_dir=""
    for candidate in /usr/libexec/webkit2gtk-4.1 /usr/lib/x86_64-linux-gnu/webkit2gtk-4.1 /usr/lib64/webkit2gtk-4.1; do
        if [ -d "$candidate" ]; then
            webkit_dir="$candidate"
            break
        fi
    done
    if [ -z "$webkit_dir" ]; then
        local wkp
        wkp=$(find /usr -name "WebKitWebProcess" -path "*webkit2gtk*" 2>/dev/null | head -1)
        if [ -n "$wkp" ]; then
            webkit_dir=$(dirname "$wkp")
        fi
    fi
    if [ -n "$webkit_dir" ] && [ -n "$webkit_hardcoded" ]; then
        local webkit_relative="././${webkit_hardcoded#/usr}"
        echo "  Patching WebKit path: $webkit_hardcoded -> $webkit_relative"
        LC_ALL=C sed -i "s|$webkit_hardcoded|$webkit_relative|g" "$appdir/usr/lib/libwebkit2gtk-4.1.so.0"
        # Copy helpers to the relative path that the patched .so expects
        local helpers_dest="$appdir${webkit_hardcoded#/usr}"
        mkdir -p "$helpers_dest"
        cp "$webkit_dir/WebKitWebProcess" "$helpers_dest/"
        cp "$webkit_dir/WebKitNetworkProcess" "$helpers_dest/"
        # Copy injected bundle if present
        if [ -d "$webkit_dir/injected-bundle" ]; then
            cp -r "$webkit_dir/injected-bundle" "$helpers_dest/"
        fi
        echo "  Bundling WebKit helpers from $webkit_dir"
    else
        echo -e "  ${YELLOW}[WARN]${NC} WebKit helpers or library not found"
    fi

    # Bundle GLib compiled schemas
    if [ -f "/usr/share/glib-2.0/schemas/gschemas.compiled" ]; then
        echo "  Bundling GLib schemas..."
        mkdir -p "$appdir/usr/share/glib-2.0/schemas"
        cp /usr/share/glib-2.0/schemas/gschemas.compiled "$appdir/usr/share/glib-2.0/schemas/"
    fi

    # Bundle GIO modules (TLS support)
    local gio_dir
    gio_dir=$(pkg-config --variable=giomoduledir gio-2.0 2>/dev/null)
    if [ -z "$gio_dir" ] || [ ! -d "$gio_dir" ]; then
        for candidate in /usr/lib/x86_64-linux-gnu/gio/modules /usr/lib64/gio/modules; do
            if [ -d "$candidate" ]; then
                gio_dir="$candidate"
                break
            fi
        done
    fi
    if [ -n "$gio_dir" ] && [ -d "$gio_dir" ]; then
        echo "  Bundling GIO modules from $gio_dir..."
        mkdir -p "$appdir/usr/lib/gio/modules"
        cp "$gio_dir"/*.so "$appdir/usr/lib/gio/modules/"
    fi

    # Bundle GDK pixbuf loaders
    local pixbuf_module_dir
    pixbuf_module_dir=$(pkg-config --variable=gdk_pixbuf_moduledir gdk-pixbuf-2.0 2>/dev/null)
    local pixbuf_dir=""
    if [ -n "$pixbuf_module_dir" ] && [ -d "$pixbuf_module_dir" ]; then
        pixbuf_dir=$(dirname "$pixbuf_module_dir")
    else
        for candidate in /usr/lib/x86_64-linux-gnu/gdk-pixbuf-2.0/2.10.0 /usr/lib64/gdk-pixbuf-2.0/2.10.0; do
            if [ -d "$candidate" ]; then
                pixbuf_dir="$candidate"
                break
            fi
        done
    fi
    if [ -n "$pixbuf_dir" ] && compgen -G "$pixbuf_dir/loaders/*.so" > /dev/null 2>&1; then
        echo "  Bundling GDK pixbuf loaders..."
        mkdir -p "$appdir/usr/lib/gdk-pixbuf-2.0/2.10.0/loaders"
        cp "$pixbuf_dir/loaders"/*.so "$appdir/usr/lib/gdk-pixbuf-2.0/2.10.0/loaders/"
        if command -v gdk-pixbuf-query-loaders &>/dev/null; then
            GDK_PIXBUF_MODULEDIR="$appdir/usr/lib/gdk-pixbuf-2.0/2.10.0/loaders" \
                gdk-pixbuf-query-loaders > "$appdir/usr/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache"
        fi
    fi

    # Bundle GStreamer plugins (loaded via dlopen, invisible to ldd)
    # Required for WebM/VP8/VP9 video playback in WebKit
    local gst_plugin_dir
    gst_plugin_dir=$(pkg-config --variable=pluginsdir gstreamer-1.0 2>/dev/null)
    if [ -z "$gst_plugin_dir" ] || [ ! -d "$gst_plugin_dir" ]; then
        for candidate in /usr/lib64/gstreamer-1.0 /usr/lib/x86_64-linux-gnu/gstreamer-1.0; do
            if [ -d "$candidate" ]; then
                gst_plugin_dir="$candidate"
                break
            fi
        done
    fi
    if [ -n "$gst_plugin_dir" ] && [ -d "$gst_plugin_dir" ]; then
        echo "  Bundling GStreamer plugins from $gst_plugin_dir..."
        mkdir -p "$appdir/usr/lib/gstreamer-1.0"
        local gst_plugins=(
            coreelements typefindfunctions app playback matroska vpx
            opus vorbis ogg audioconvert audioresample videoconvertscale
            autodetect volume opengl gio
        )
        for plugin in "${gst_plugins[@]}"; do
            local found
            found=$(compgen -G "$gst_plugin_dir/libgst${plugin}.*" 2>/dev/null | head -1)
            if [ -n "$found" ]; then
                cp "$found" "$appdir/usr/lib/gstreamer-1.0/"
            else
                echo -e "    ${YELLOW}[WARN]${NC} GStreamer plugin not found: $plugin"
            fi
        done

        # Bundle GStreamer plugin scanner
        # Path varies: Fedora=/usr/libexec/gstreamer-1.0/, Ubuntu=/usr/lib/.../gstreamer1.0/gstreamer-1.0/
        local gst_scanner=""
        local gst_scanner_dir
        gst_scanner_dir=$(pkg-config --variable=pluginscannerdir gstreamer-1.0 2>/dev/null)
        if [ -n "$gst_scanner_dir" ] && [ -x "$gst_scanner_dir/gst-plugin-scanner" ]; then
            gst_scanner="$gst_scanner_dir/gst-plugin-scanner"
        elif [ -x "/usr/libexec/gstreamer-1.0/gst-plugin-scanner" ]; then
            gst_scanner="/usr/libexec/gstreamer-1.0/gst-plugin-scanner"
        else
            gst_scanner=$(find /usr -name "gst-plugin-scanner" -path "*/gstreamer-1.0/*" 2>/dev/null | head -1)
        fi
        if [ -n "$gst_scanner" ]; then
            mkdir -p "$appdir/usr/libexec/gstreamer-1.0"
            cp "$gst_scanner" "$appdir/usr/libexec/gstreamer-1.0/"
            echo "  GStreamer scanner bundled from $gst_scanner"
        else
            echo -e "    ${YELLOW}[WARN]${NC} GStreamer plugin scanner not found"
        fi
    else
        echo -e "  ${YELLOW}[WARN]${NC} GStreamer plugin directory not found, skipping"
    fi

    echo -e "  ${GREEN}Libraries bundled${NC}"

    # Create AppRun with install/uninstall support
    # Remove linuxdeploy's AppRun (symlink to binary) to avoid overwriting the binary
    rm -f "$appdir/AppRun"
    cat > "$appdir/AppRun" << 'APPRUN'
#!/bin/bash
SELF=$(readlink -f "$0")
HERE=${SELF%/*}
APPIMAGE="${APPIMAGE:-$SELF}"
APP_NAME="__DISPLAY_NAME__"
BINARY_NAME="__BINARY_NAME__"
DESKTOP_ID="__DESKTOP_ID__"
INSTALL_DIR="$HOME/.local/bin"
DESKTOP_DIR="$HOME/.local/share/applications"
ICON_DIR="$HOME/.local/share/icons"

# Bundled library paths
export LD_LIBRARY_PATH="${HERE}/usr/lib:${LD_LIBRARY_PATH}"
export GIO_MODULE_DIR="${HERE}/usr/lib/gio/modules"
export GDK_PIXBUF_MODULE_FILE="${HERE}/usr/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache"
export GSETTINGS_SCHEMA_DIR="${HERE}/usr/share/glib-2.0/schemas"

# GStreamer plugin paths (bundled for WebM/VP8/VP9 video playback)
export GST_PLUGIN_PATH="${HERE}/usr/lib/gstreamer-1.0"
export GST_PLUGIN_SYSTEM_PATH=""
export GST_PLUGIN_SCANNER="${HERE}/usr/libexec/gstreamer-1.0/gst-plugin-scanner"
export GST_REGISTRY="${HOME}/.cache/capydeploy/gst-registry-${BINARY_NAME}.bin"

# WebKit helpers use paths patched to be relative (././ prefix),
# so we must cd to the AppDir root for them to resolve correctly.
cd "${HERE}"

install_app() {
    echo "Installing $APP_NAME..."

    mkdir -p "$INSTALL_DIR" "$DESKTOP_DIR" "$ICON_DIR"

    # Move AppImage
    DEST="$INSTALL_DIR/$(basename "$APPIMAGE")"
    if [ "$APPIMAGE" != "$DEST" ]; then
        mv "$APPIMAGE" "$DEST"
        chmod +x "$DEST"
        echo "  Moved to: $DEST"
    fi

    # Extract and install icon
    "$DEST" --appimage-extract "$DESKTOP_ID.png" >/dev/null 2>&1
    if [ -f "squashfs-root/$DESKTOP_ID.png" ]; then
        cp "squashfs-root/$DESKTOP_ID.png" "$ICON_DIR/$DESKTOP_ID.png"
        rm -rf squashfs-root
        echo "  Icon installed"
    fi

    # Create .desktop entry
    cat > "$DESKTOP_DIR/$DESKTOP_ID.desktop" << DESKTOP
[Desktop Entry]
Name=$APP_NAME
Comment=Deploy games to Steam Deck and Linux devices
Exec=$DEST --run
Icon=$ICON_DIR/$DESKTOP_ID.png
StartupWMClass=$DESKTOP_ID
Type=Application
Categories=Game;Development;
Terminal=false
DESKTOP
    echo "  Desktop entry created"
    echo ""
    echo "Installation complete! You can find the app in your application menu."
}

uninstall_app() {
    echo "Uninstalling $APP_NAME..."
    find "$INSTALL_DIR" -maxdepth 1 -iname "*capydeploy*$(echo "$BINARY_NAME" | sed 's/capydeploy-//')*.AppImage" -delete 2>/dev/null
    rm -f "$DESKTOP_DIR/$DESKTOP_ID.desktop"
    rm -f "$ICON_DIR/$DESKTOP_ID.png"
    echo "Uninstalled."
}

case "$1" in
    --install)
        install_app
        exit 0
        ;;
    --uninstall)
        uninstall_app
        exit 0
        ;;
    --run)
        shift
        export PATH="${HERE}/usr/bin:${PATH}"
        exec "${HERE}/usr/bin/$BINARY_NAME" "$@"
        ;;
    --help)
        echo "Usage: $(basename "$APPIMAGE") [OPTIONS]"
        echo ""
        echo "Options:"
        echo "  --install     Install to ~/.local/bin and create desktop entry"
        echo "  --uninstall   Remove installation"
        echo "  --run         Run without install check (used by .desktop)"
        echo "  --help        Show this help"
        exit 0
        ;;
esac

# Auto-install prompt when double-clicked (no terminal attached)
if [[ "$APPIMAGE" != "$INSTALL_DIR"/* ]] && [ ! -t 0 ]; then
    if command -v zenity &>/dev/null; then
        if zenity --question --title="Install $APP_NAME" \
            --text="Install to ~/.local/bin and create menu entry?" \
            --width=300 2>/dev/null; then
            install_app
            exec "$INSTALL_DIR/$(basename "$APPIMAGE")" --run "$@"
        fi
    elif command -v kdialog &>/dev/null; then
        if kdialog --yesno "Install to ~/.local/bin and create menu entry?" \
            --title "Install $APP_NAME" 2>/dev/null; then
            install_app
            exec "$INSTALL_DIR/$(basename "$APPIMAGE")" --run "$@"
        fi
    fi
fi

# Run the app
export PATH="${HERE}/usr/bin:${PATH}"
exec "${HERE}/usr/bin/$BINARY_NAME" "$@"
APPRUN

    # Replace placeholders
    sed -i "s/__BINARY_NAME__/$binary_name/g" "$appdir/AppRun"
    sed -i "s/__DISPLAY_NAME__/$display_name/g" "$appdir/AppRun"
    sed -i "s/__DESKTOP_ID__/$desktop_id/g" "$appdir/AppRun"
    chmod +x "$appdir/AppRun"

    # Build AppImage
    mkdir -p "$appimage_dir"
    ARCH=$appimage_arch "$appimagetool" "$appdir" "$appimage_dir/$appimage_name" 2>/dev/null

    # Cleanup AppDir
    rm -rf "$appdir"

    echo -e "  ${GREEN}$appimage_name created${NC}"
}

# ============================================
# [1/6] Check required tools
# ============================================

echo -e "${YELLOW}[1/6]${NC} Checking required tools..."
echo

if ! command -v cargo &> /dev/null; then
    echo -e "${RED}[ERROR]${NC} cargo not found."
    echo "Install Rust from: https://rustup.rs/"
    exit 1
fi
CARGO_VERSION=$(cargo --version | awk '{print $2}')
echo -e "  cargo: ${GREEN}${CARGO_VERSION}${NC}"

if ! command -v bun &> /dev/null; then
    echo -e "${RED}[ERROR]${NC} bun not found."
    echo "Install from: https://bun.sh"
    exit 1
fi
BUN_VERSION=$(bun --version 2>/dev/null || echo "unknown")
echo -e "  bun: ${GREEN}${BUN_VERSION}${NC}"

# npm is only needed for Decky if bun is unavailable (already checked above)
if command -v npm &> /dev/null; then
    NPM_VERSION=$(npm --version 2>/dev/null || echo "unknown")
    echo -e "  npm: ${GREEN}${NPM_VERSION}${NC} (for Decky)"
fi

echo
echo -e "  ${GREEN}All tools OK!${NC}"
echo

# ============================================
# [2/6] Init submodules
# ============================================

echo -e "${YELLOW}[2/6]${NC} Initializing submodules..."
git submodule update --init --recursive
echo -e "  ${GREEN}Done${NC}"
echo

# ============================================
# [3/6] Build frontends
# ============================================

echo -e "${YELLOW}[3/6]${NC} Building frontends..."
echo

build_frontend() {
    local name="$1"
    local dir="$2"

    echo -e "  ${YELLOW}[$name]${NC} Installing dependencies & building..."
    pushd "$ROOT_DIR/$dir" > /dev/null
    if [ $SKIP_DEPS -eq 0 ]; then
        bun install --frozen-lockfile
    fi
    bun run build
    popd > /dev/null
    echo -e "  ${GREEN}[$name]${NC} Frontend ready"
}

if [ $PARALLEL -eq 1 ]; then
    build_frontend "Hub" "apps/hub-tauri/frontend" &
    PID_HUB_FE=$!
    build_frontend "Agent" "apps/agents/agent-tauri/frontend" &
    PID_AGENT_FE=$!
    wait $PID_HUB_FE
    wait $PID_AGENT_FE
else
    build_frontend "Hub" "apps/hub-tauri/frontend"
    build_frontend "Agent" "apps/agents/agent-tauri/frontend"
fi

echo

# ============================================
# [4/6] Build Linux (cargo)
# ============================================

echo -e "${YELLOW}[4/6]${NC} Building Linux binaries (cargo release)..."
echo

if cargo build --release -p capydeploy-hub-tauri -p capydeploy-agent-tauri; then
    mkdir -p "$DIST_DIR/linux"
    cp "target/release/capydeploy-hub-tauri" "$DIST_DIR/linux/"
    cp "target/release/capydeploy-agent-tauri" "$DIST_DIR/linux/"
    RESULTS[linux]="success"
    echo
    echo -e "  ${GREEN}Linux binaries ready${NC}"
else
    RESULTS[linux]="failed"
    echo -e "  ${RED}Linux build FAILED${NC}"
fi

echo

# ============================================
# [5/6] Generate AppImages
# ============================================

echo -e "${YELLOW}[5/6]${NC} Generating AppImages..."
echo

if [ "${RESULTS[linux]}" = "success" ]; then
    generate_appimage \
        "capydeploy-hub-tauri" \
        "CapyDeploy Hub" \
        "apps/hub-tauri/src-tauri/icons/icon.png" \
        "CapyDeploy_Hub.AppImage" \
        "capydeploy-hub" && RESULTS[appimage_hub]="success" || RESULTS[appimage_hub]="failed"

    generate_appimage \
        "capydeploy-agent-tauri" \
        "CapyDeploy Agent" \
        "apps/agents/agent-tauri/src-tauri/icons/icon.png" \
        "CapyDeploy_Agent.AppImage" \
        "capydeploy-agent" && RESULTS[appimage_agent]="success" || RESULTS[appimage_agent]="failed"
else
    echo -e "  ${YELLOW}[SKIP]${NC} Linux build failed, skipping AppImages"
    RESULTS[appimage_hub]="skipped"
    RESULTS[appimage_agent]="skipped"
fi

echo

# ============================================
# [6/6] Build Decky plugin
# ============================================

echo -e "${YELLOW}[6/6]${NC} Building Decky plugin..."
echo

if [ -f "apps/agents/decky/build.sh" ]; then
    if (cd apps/agents/decky && ./build.sh); then
        RESULTS[decky]="success"
        echo -e "  ${GREEN}Decky plugin ready${NC}"
    else
        RESULTS[decky]="failed"
        echo -e "  ${RED}Decky build FAILED${NC}"
    fi
else
    RESULTS[decky]="skipped"
    echo -e "  ${YELLOW}[SKIP]${NC} Decky build script not found"
fi

echo
echo "============================================"
echo "  Build Summary"
echo "============================================"
echo

echo "Output directory: $DIST_DIR"
echo

# Report a step's outcome. Trusts the RESULTS map first so stale artifacts
# from earlier (successful) runs cannot mask a failure in the current run.
#
# Usage: check_artifact <label> <path> <status> [size_unit]
#   status: "success" | "failed" | "skipped"
#   size_unit: "MB" (default) or "KB"
check_artifact() {
    local label="$1"
    local path="$2"
    local status="$3"
    local size_unit="${4:-MB}"

    if [ "$status" = "failed" ]; then
        echo -e "  ${RED}✗${NC} $label: BUILD FAILED"
        return
    fi
    if [ "$status" = "skipped" ]; then
        echo -e "  ${YELLOW}⊘${NC} $label: skipped"
        return
    fi

    # Status is "success" — verify the expected artifact actually exists.
    if [ -z "$path" ] || [ ! -f "$path" ]; then
        echo -e "  ${RED}✗${NC} $label: MISSING (reported success but artifact not found)"
        return
    fi

    local size
    size=$(stat -c%s "$path" 2>/dev/null || echo "0")
    local display
    if [ "$size_unit" = "KB" ]; then
        display="$((size / 1024)) KB"
    else
        display="$((size / 1048576)) MB"
    fi
    echo -e "  ${GREEN}✓${NC} $label: $display"
}

# Linux
echo -e "${YELLOW}Linux:${NC}"
check_artifact "Hub" "$DIST_DIR/linux/capydeploy-hub-tauri" "${RESULTS[linux]}"
check_artifact "Agent" "$DIST_DIR/linux/capydeploy-agent-tauri" "${RESULTS[linux]}"

# AppImages
echo -e "${YELLOW}AppImages:${NC}"
check_artifact "Hub" "$DIST_DIR/appimage/CapyDeploy_Hub.AppImage" "${RESULTS[appimage_hub]}"
check_artifact "Agent" "$DIST_DIR/appimage/CapyDeploy_Agent.AppImage" "${RESULTS[appimage_agent]}"

# Decky
echo -e "${YELLOW}Decky:${NC}"
DECKY_ZIP=$(find "$DIST_DIR/decky" -name "*.zip" 2>/dev/null | head -1)
check_artifact "Plugin" "$DECKY_ZIP" "${RESULTS[decky]}" KB

echo

# Propagate failures: exit non-zero so CI and shell callers catch the
# failure. Previously the script always returned 0, even when steps like
# the Decky plugin build were marked as failed in RESULTS.
failed_steps=()
for step in "${!RESULTS[@]}"; do
    if [ "${RESULTS[$step]}" = "failed" ]; then
        failed_steps+=("$step")
    fi
done

if [ ${#failed_steps[@]} -gt 0 ]; then
    echo -e "${RED}Build finished with ${#failed_steps[@]} failed step(s): ${failed_steps[*]}${NC}"
    exit 1
fi

echo "Done!"
