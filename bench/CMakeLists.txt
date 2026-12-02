cmake_minimum_required(VERSION 3.15)
project(ktrace_benchmark C ASM)

add_library(ktrace_bench_loop SHARED loop.S)
set_target_properties(ktrace_bench_loop PROPERTIES LINKER_LANGUAGE C)

add_executable(ktrace_bench main.c)
target_compile_features(ktrace_bench PRIVATE c_std_11)
target_compile_options(ktrace_bench PRIVATE -Wall -Wextra -Werror)
target_link_libraries(ktrace_bench PRIVATE ktrace_bench_loop)

add_executable(ktrace_bench_verify verify.c)
target_include_directories(ktrace_bench_verify PRIVATE ../user/include ../user/src)
target_compile_options(ktrace_bench_verify PRIVATE -Wall -Wextra -Werror)
