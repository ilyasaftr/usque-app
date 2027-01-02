# Headers and static loader only. The installed Evergreen runtime is discovered
# at runtime; this build never downloads or installs a browser runtime.
set(TRANSQUE_WEBVIEW2_VERSION "1.0.4258.31")
set(TRANSQUE_WEBVIEW2_SHA256 "56f7f4b8bf9aee4b8efefbbdd4f67d5f74ebd1b100ed0806da71bf76af481aa9")
set(TRANSQUE_WEBVIEW2_PACKAGE "${CMAKE_BINARY_DIR}/webview2-${TRANSQUE_WEBVIEW2_VERSION}.nupkg")
set(TRANSQUE_WEBVIEW2_ROOT "${CMAKE_BINARY_DIR}/webview2-${TRANSQUE_WEBVIEW2_VERSION}")
if(DEFINED ENV{TRANSQUE_WEBVIEW2_NUPKG})
  set(TRANSQUE_WEBVIEW2_PACKAGE "$ENV{TRANSQUE_WEBVIEW2_NUPKG}")
endif()
if(NOT EXISTS "${TRANSQUE_WEBVIEW2_PACKAGE}")
  file(DOWNLOAD
    "https://api.nuget.org/v3-flatcontainer/microsoft.web.webview2/${TRANSQUE_WEBVIEW2_VERSION}/microsoft.web.webview2.${TRANSQUE_WEBVIEW2_VERSION}.nupkg"
    "${TRANSQUE_WEBVIEW2_PACKAGE}"
    EXPECTED_HASH "SHA256=${TRANSQUE_WEBVIEW2_SHA256}"
    TLS_VERIFY ON TIMEOUT 120 STATUS TRANSQUE_WEBVIEW2_DOWNLOAD)
  list(GET TRANSQUE_WEBVIEW2_DOWNLOAD 0 TRANSQUE_WEBVIEW2_STATUS)
  if(NOT TRANSQUE_WEBVIEW2_STATUS EQUAL 0)
    message(FATAL_ERROR "The pinned WebView2 SDK could not be fetched.")
  endif()
endif()
file(SHA256 "${TRANSQUE_WEBVIEW2_PACKAGE}" TRANSQUE_WEBVIEW2_ACTUAL_SHA256)
if(NOT TRANSQUE_WEBVIEW2_ACTUAL_SHA256 STREQUAL TRANSQUE_WEBVIEW2_SHA256)
  message(FATAL_ERROR "WebView2 SDK package digest mismatch.")
endif()
# Re-extract verified bytes, so a stale cache cannot substitute a header/loader.
file(MAKE_DIRECTORY "${TRANSQUE_WEBVIEW2_ROOT}")
execute_process(COMMAND "${CMAKE_COMMAND}" -E tar xf "${TRANSQUE_WEBVIEW2_PACKAGE}"
  WORKING_DIRECTORY "${TRANSQUE_WEBVIEW2_ROOT}" RESULT_VARIABLE TRANSQUE_WEBVIEW2_EXTRACT)
if(NOT TRANSQUE_WEBVIEW2_EXTRACT EQUAL 0)
  message(FATAL_ERROR "The pinned WebView2 SDK could not be extracted.")
endif()
if(FLUTTER_TARGET_PLATFORM STREQUAL "windows-arm64")
  set(TRANSQUE_WEBVIEW2_ARCH "arm64")
elseif(FLUTTER_TARGET_PLATFORM STREQUAL "windows-x64")
  set(TRANSQUE_WEBVIEW2_ARCH "x64")
else()
  message(FATAL_ERROR "Unsupported WebView2 target architecture.")
endif()
target_include_directories(${BINARY_NAME} SYSTEM PRIVATE "${TRANSQUE_WEBVIEW2_ROOT}/build/native/include")
target_link_libraries(${BINARY_NAME} PRIVATE
  "${TRANSQUE_WEBVIEW2_ROOT}/build/native/${TRANSQUE_WEBVIEW2_ARCH}/WebView2LoaderStatic.lib"
  "bcrypt.lib" "version.lib")
