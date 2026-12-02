cmake_minimum_required(VERSION 3.15)

project(ktrace_user C)

set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

add_executable(ktrace
	src/main.c
	src/client.c
	src/decoder.c
	src/resolve.c
	src/writer.c
)

option(KTRACE_BENCH_DRAIN_AB "Compare the small-drain polling delay in the benchmark CLI" OFF)
option(KTRACE_RELEASE_CANDIDATE "Build the release CLI with a short delay after small drains" OFF)
if(KTRACE_RELEASE_CANDIDATE AND KTRACE_BENCH_DRAIN_AB)
	message(FATAL_ERROR "Choose either the release candidate or the instrumented drain trial")
endif()
if(KTRACE_RELEASE_CANDIDATE)
	target_compile_definitions(ktrace PRIVATE KTRACE_RELEASE_CANDIDATE)
elseif(KTRACE_BENCH_DRAIN_AB)
	target_compile_definitions(ktrace PRIVATE KTRACE_BENCH_DRAIN_AB)
endif()

target_include_directories(ktrace PRIVATE
	"${CMAKE_CURRENT_SOURCE_DIR}/include"
	"${CMAKE_CURRENT_SOURCE_DIR}/src"
)

target_compile_options(ktrace PRIVATE
	-Wall -Wextra -Werror -Oz -pthread
	-ffunction-sections -fdata-sections
	-fvisibility=hidden -g0
)

target_link_options(ktrace PRIVATE
	-pthread -Wl,--gc-sections -s
)
