cmake_minimum_required(VERSION 3.15)

set(KPM_NAME ktrace)
project(${KPM_NAME} C)

set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

set(KP_DIR "${CMAKE_CURRENT_SOURCE_DIR}/../../KernelPatch" CACHE PATH
	"Path to the KernelPatch source tree")
if(NOT IS_DIRECTORY "${KP_DIR}/kernel")
	message(FATAL_ERROR "KernelPatch not found at ${KP_DIR}")
endif()

set(KPM_SOURCES
	src/main.c
	src/core/control.c
	src/core/ring.c
	src/core/tracer.c
	src/core/hwbp.c
	src/compat/compat.c
	src/compat/btf.c
)

add_library(${KPM_NAME}_obj OBJECT ${KPM_SOURCES})
target_include_directories(${KPM_NAME}_obj PRIVATE
	"${CMAKE_CURRENT_SOURCE_DIR}"
	"${CMAKE_CURRENT_SOURCE_DIR}/include"
	"${CMAKE_CURRENT_SOURCE_DIR}/src"
)
target_include_directories(${KPM_NAME}_obj SYSTEM PRIVATE
	"${KP_DIR}/kernel"
	"${KP_DIR}/kernel/include"
	"${KP_DIR}/kernel/patch/include"
	"${KP_DIR}/kernel/linux/include"
	"${KP_DIR}/kernel/linux/arch/arm64/include"
	"${KP_DIR}/kernel/linux/tools/arch/arm64/include"
)
target_compile_definitions(${KPM_NAME}_obj PRIVATE
	__KERNEL__ __LINUX__ __aarch64__
)
target_compile_options(${KPM_NAME}_obj PRIVATE
	--target=aarch64-linux-android24
	-Wall -Wextra -Werror -Oz -std=gnu17
	-fno-builtin -mgeneral-regs-only -flto
	-fno-PIC -fno-data-sections -fno-function-sections
	-fno-asynchronous-unwind-tables -fno-unwind-tables
	-fno-stack-protector -fno-common -fvisibility=hidden
	-mno-outline-atomics
	-nostdinc -ffreestanding -g0
	-UANDROID -U_FORTIFY_SOURCE
)

set(MODULE_LDS "${CMAKE_CURRENT_SOURCE_DIR}/linker.lds")
set(KPM_LINKED_IR "${CMAKE_BINARY_DIR}/${KPM_NAME}.linked.bc")
set(KPM_IR "${CMAKE_BINARY_DIR}/${KPM_NAME}.bc")
set(KPM_OBJ "${CMAKE_BINARY_DIR}/${KPM_NAME}.o")
set(KPM_OUT "${CMAKE_BINARY_DIR}/${KPM_NAME}.kpm")

get_filename_component(LLVM_BIN_DIR "${CMAKE_C_COMPILER}" DIRECTORY)
find_program(LLVM_LINK
	NAMES llvm-link llvm-link.exe
	HINTS "${LLVM_BIN_DIR}"
	NO_DEFAULT_PATH
)
find_program(LLVM_OPT
	NAMES opt opt.exe
	HINTS "${LLVM_BIN_DIR}"
	NO_DEFAULT_PATH
)
if(NOT LLVM_LINK OR NOT LLVM_OPT)
	message(FATAL_ERROR "llvm-link and opt must be next to ${CMAKE_C_COMPILER}")
endif()

add_custom_command(
	OUTPUT "${KPM_OUT}"
	BYPRODUCTS "${KPM_LINKED_IR}" "${KPM_IR}" "${KPM_OBJ}"
	COMMAND "${LLVM_LINK}" -o "${KPM_LINKED_IR}"
		$<TARGET_OBJECTS:${KPM_NAME}_obj>
	COMMAND "${LLVM_OPT}" -passes=internalize,globaldce
		"${KPM_LINKED_IR}" -o "${KPM_IR}"
	COMMAND "${CMAKE_C_COMPILER}"
		"$<TARGET_PROPERTY:${KPM_NAME}_obj,COMPILE_OPTIONS>"
		-fno-lto -Wno-unused-command-line-argument
		-c "${KPM_IR}" -o "${KPM_OBJ}"
	COMMAND "${CMAKE_LINKER}" -m aarch64linux -r --discard-all
		-T "${MODULE_LDS}" -o "${KPM_OUT}" "${KPM_OBJ}"
	COMMAND "${CMAKE_STRIP}" --strip-unneeded
		--remove-section=.comment --remove-section=.note.GNU-stack
		"${KPM_OUT}"
	DEPENDS $<TARGET_OBJECTS:${KPM_NAME}_obj> "${MODULE_LDS}"
	COMMENT "Linking ${KPM_NAME}.kpm"
	COMMAND_EXPAND_LISTS
	VERBATIM
)

add_custom_target(${KPM_NAME} ALL DEPENDS "${KPM_OUT}")
