@echo off
rem Windows on ARM: the speech library refuses Microsoft's compiler, so it is built with clang and Microsoft's libraries.
setlocal
set "PATH=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer;%PATH%"
for /f "usebackq delims=" %%i in (`vswhere.exe -latest -products * -property installationPath`) do set "VS=%%i"
call "%VS%\VC\Auxiliary\Build\vcvarsarm64.bat" >nul || exit /b 1
set "PATH=%ProgramFiles%\LLVM\bin;%PATH%"
set "LIBCLANG_PATH=%ProgramFiles%\LLVM\bin"
set "CMAKE_GENERATOR=NMake Makefiles"
set CC=clang-cl
set CXX=clang-cl
set CXXFLAGS=/EHsc
set /p V=<"%VS%\VC\Auxiliary\Build\Microsoft.VCToolsVersion.default.txt"
set "MS=%VS:\=/%/VC/Tools/MSVC/%V%/"
set BINDGEN_EXTRA_CLANG_ARGS="-I%MS%include"
cd /d "%~dp0"
cargo %*
