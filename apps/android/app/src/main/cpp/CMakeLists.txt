cmake_minimum_required(VERSION 3.22.1)
project(avymic C)

include(FetchContent)
set(OPUS_BUILD_SHARED_LIBRARY OFF)
set(OPUS_BUILD_TESTING OFF)
set(OPUS_BUILD_PROGRAMS OFF)
set(OPUS_INSTALL_PKG_CONFIG_MODULE OFF)
set(OPUS_INSTALL_CMAKE_CONFIG_MODULE OFF)
FetchContent_Declare(
    opus
    URL https://downloads.xiph.org/releases/opus/opus-1.5.2.tar.gz
    URL_HASH SHA256=65c1d2f78b9f2fb20082c38cbe47c951ad5839345876e46941612ee87f9a7ce1
)
FetchContent_MakeAvailable(opus)

add_library(avymic SHARED opus_jni.c)
target_link_libraries(avymic PRIVATE opus)
# Devices with 16 KiB memory pages reject libraries aligned to 4 KiB.
target_link_options(avymic PRIVATE "-Wl,-z,max-page-size=16384")
