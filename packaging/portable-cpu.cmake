# Release builds run on machines other than the one that built them, so the
# speech recognition library (whisper.cpp, built through whisper-rs) must not
# be tuned to the build machine's processor. With GGML_NATIVE off it targets
# AVX2, FMA and F16C instead, which x86-64 processors from about 2013 on have.
# On Apple silicon it keeps the compiler's default target, the M1, so the
# Mac app runs on every Apple silicon Mac.
#
# Used through CMAKE_PROJECT_INCLUDE_BEFORE, which whisper-rs passes on to
# CMake; see .github/workflows/release.yml.
set(GGML_NATIVE OFF CACHE BOOL "Do not tune for the build machine" FORCE)
