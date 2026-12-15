cmake_minimum_required(VERSION 3.15)

project(ktrace_user C)

set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

include(FetchContent)
if(POLICY CMP0135)
	cmake_policy(SET CMP0135 NEW)
endif()
FetchContent_Declare(xz_embedded
	URL https://codeload.github.com/tukaani-project/xz-embedded/tar.gz/refs/tags/v2024-12-30
	URL_HASH SHA256=ee12fa8c49c9c0ef4a144af4234d2530d786c1ce14247a7d5fc92a946628977d
)
FetchContent_MakeAvailable(xz_embedded)
set(XZ_SRC "${xz_embedded_SOURCE_DIR}/linux/lib/xz")
add_library(kt_xz STATIC
	"${XZ_SRC}/xz_crc32.c" "${XZ_SRC}/xz_crc64.c" "${XZ_SRC}/xz_sha256.c"
	"${XZ_SRC}/xz_dec_stream.c" "${XZ_SRC}/xz_dec_lzma2.c" "${XZ_SRC}/xz_dec_bcj.c"
)
target_include_directories(kt_xz PUBLIC "${xz_embedded_SOURCE_DIR}/linux/include/linux"
	PRIVATE "${xz_embedded_SOURCE_DIR}/userspace")
target_compile_definitions(kt_xz PUBLIC XZ_USE_CRC64 PRIVATE XZ_USE_SHA256 XZ_DEC_ARM64)
target_compile_options(kt_xz PRIVATE -Oz -fvisibility=hidden)

add_executable(ktrace
	main.c
	src/affinity.c
	src/client.c
	src/config.c
	src/io.c
	src/options.c
	src/output.c
	src/report.c
	src/session.c
	src/resolve.c
	src/snaprules.c
	src/symbols.c
	src/trailer.c
	src/writer.c
)

target_include_directories(ktrace PRIVATE
	"${CMAKE_CURRENT_SOURCE_DIR}/include"
	"${CMAKE_CURRENT_SOURCE_DIR}/src"
)

target_link_libraries(ktrace PRIVATE kt_xz)

target_compile_options(ktrace PRIVATE
	-Wall -Wextra -Werror -Oz -pthread
	-ffunction-sections -fdata-sections
	-fvisibility=hidden -g0
)

target_link_options(ktrace PRIVATE
	-pthread -Wl,--gc-sections -s
)
