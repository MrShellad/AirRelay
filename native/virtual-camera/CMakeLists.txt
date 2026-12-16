cmake_minimum_required(VERSION 3.22)
project(AirRelayVirtualCam LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

add_library(AirRelayVirtualCam SHARED
    src/SharedFrameReader.cpp
    src/MediaSource.cpp
)

target_include_directories(AirRelayVirtualCam PRIVATE
    include
    src
)

target_compile_definitions(AirRelayVirtualCam PRIVATE
    UNICODE
    _UNICODE
    WIN32_LEAN_AND_MEAN
    NOMINMAX
)

target_link_libraries(AirRelayVirtualCam PRIVATE
    mfplat
    mf
    mfuuid
    ole32
    advapi32
)
