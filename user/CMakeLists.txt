cmake_minimum_required(VERSION 3.15)

project(ktrace_user C)

set(CMAKE_C_STANDARD 11)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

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

target_compile_options(ktrace PRIVATE
	-Wall -Wextra -Werror -Oz -pthread
	-ffunction-sections -fdata-sections
	-fvisibility=hidden -g0
)

target_link_options(ktrace PRIVATE
	-pthread -Wl,--gc-sections -s
)
