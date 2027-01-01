cmake_minimum_required(VERSION 3.22)

project(Posthutch LANGUAGES CXX)
if(APPLE)
    enable_language(OBJCXX)
endif()

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_AUTOMOC ON)

find_package(Qt6 REQUIRED COMPONENTS Core Gui Widgets Svg WebEngineWidgets PrintSupport)

# Resolve Rust C-API static library (release first, fallback to debug).
if(NOT DEFINED POSTHUTCH_CAPI_LIB)
    set(_capi_release "${CMAKE_CURRENT_SOURCE_DIR}/../../target/release/libposthutch_capi.a")
    set(_capi_debug   "${CMAKE_CURRENT_SOURCE_DIR}/../../target/debug/libposthutch_capi.a")
    if(EXISTS "${_capi_release}")
        set(POSTHUTCH_CAPI_LIB "${_capi_release}" CACHE FILEPATH "Path to libposthutch_capi.a")
    elseif(EXISTS "${_capi_debug}")
        set(POSTHUTCH_CAPI_LIB "${_capi_debug}" CACHE FILEPATH "Path to libposthutch_capi.a")
    else()
        set(POSTHUTCH_CAPI_LIB "${_capi_release}" CACHE FILEPATH "Path to libposthutch_capi.a")
    endif()
endif()

set(POSTHUTCH_SOURCES
    src/main.cpp
    src/platform/MacWindowChrome.h
    src/platform/MacSpellChecker.h
    src/core/CoreBridge.h
    src/core/CoreBridge.cpp
    src/theme/Appearance.h
    src/theme/Appearance.cpp
    src/theme/Palette.h
    src/theme/Palette.cpp
    src/theme/IconSet.h
    src/theme/IconSet.cpp
    src/theme/PosthutchScrollBar.h
    src/theme/PosthutchScrollBar.cpp
    src/theme/ClassicSplitter.h
    src/theme/ClassicSplitter.cpp
    src/ui/MailboxSidebar.h
    src/ui/MailboxSidebar.cpp
    src/ui/MailboxDrawer.h
    src/ui/MailboxDrawer.cpp
    src/ui/MessageListView.h
    src/ui/MessageListView.cpp
    src/ui/MessageViewer.h
    src/ui/MessageViewer.cpp
    src/ui/MessageWindow.h
    src/ui/MessageWindow.cpp
    src/ui/PreferencesDialog.h
    src/ui/PreferencesDialog.cpp
    src/ui/SyncActivityDialog.h
    src/ui/SyncActivityDialog.cpp
    src/ui/ComposeDialog.h
    src/ui/ComposeDialog.cpp
    src/ui/VoiceRecorderBar.h
    src/ui/VoiceRecorderBar.cpp
    src/ui/ToolbarCustomizeDialog.h
    src/ui/ToolbarCustomizeDialog.cpp
    src/ui/MainWindow.h
    src/ui/MainWindow.cpp
    src/ui/SnapshotRunner.h
    src/ui/SnapshotRunner.cpp
)

add_executable(Posthutch MACOSX_BUNDLE ${POSTHUTCH_SOURCES})

target_include_directories(Posthutch PRIVATE
    "${CMAKE_CURRENT_SOURCE_DIR}/include"
    "${CMAKE_CURRENT_SOURCE_DIR}/src"
)

target_link_libraries(Posthutch PRIVATE
    Qt6::Core
    Qt6::Gui
    Qt6::Widgets
    Qt6::Svg
    Qt6::WebEngineWidgets
    Qt6::PrintSupport
    "${POSTHUTCH_CAPI_LIB}"
)

if(APPLE)
    target_sources(Posthutch PRIVATE
        src/platform/MacWindowChrome.mm
        src/platform/MacSpellChecker.mm
    )
    target_link_libraries(Posthutch PRIVATE
        "-framework Security"
        "-framework CoreFoundation"
        "-framework SystemConfiguration"
        "-framework AppKit"
        "-framework Contacts"
        "-framework AVFoundation"
    )

    set(_icon_icns "${CMAKE_CURRENT_SOURCE_DIR}/../../build/icons/Posthutch.icns")
    if(EXISTS "${_icon_icns}")
        set_source_files_properties("${_icon_icns}" PROPERTIES
            MACOSX_PACKAGE_LOCATION "Resources"
        )
        target_sources(Posthutch PRIVATE "${_icon_icns}")
        set_target_properties(Posthutch PROPERTIES
            MACOSX_BUNDLE_ICON_FILE "Posthutch.icns"
        )
    endif()

    set_target_properties(Posthutch PROPERTIES
        MACOSX_BUNDLE TRUE
        MACOSX_BUNDLE_BUNDLE_NAME "Posthutch"
        MACOSX_BUNDLE_GUI_IDENTIFIER "org.posthutch.desktop"
        MACOSX_BUNDLE_BUNDLE_VERSION "1.0.1"
        MACOSX_BUNDLE_SHORT_VERSION_STRING "1.0.1"
        OUTPUT_NAME "Posthutch"
    )

    # Set CFBundleDisplayName = Posthutch+ via custom Info.plist
    set(_info_plist "${CMAKE_CURRENT_BINARY_DIR}/Info.plist")
    file(WRITE "${_info_plist}" [=[<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>Posthutch+</string>
    <key>CFBundleExecutable</key>
    <string>Posthutch</string>
    <key>CFBundleIconFile</key>
    <string>Posthutch.icns</string>
    <key>CFBundleIdentifier</key>
    <string>org.posthutch.desktop</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>Posthutch</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>1.0.1</string>
    <key>CFBundleVersion</key>
    <string>1.0.1</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSContactsUsageDescription</key>
    <string>Posthutch+ uses your macOS Address Book to autocomplete and select email recipients when composing messages.</string>
    <key>NSMicrophoneUsageDescription</key>
    <string>Posthutch+ uses your microphone to record Voice Notes.</string>
    <key>NSHumanReadableCopyright</key>
    <string>Copyright © 2026 Sanjeeva Wijeyesakere. Licensed under AGPL-3.0-or-later.</string>
</dict>
</plist>
]=])
    set_target_properties(Posthutch PROPERTIES
        MACOSX_BUNDLE_INFO_PLIST "${_info_plist}"
    )
else()
    target_sources(Posthutch PRIVATE
        src/platform/PlatformStubs.cpp
    )
    target_link_libraries(Posthutch PRIVATE
        pthread
        dl
        m
    )
endif()
