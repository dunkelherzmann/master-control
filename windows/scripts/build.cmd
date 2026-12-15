@echo off
setlocal
pushd "%~dp0..\.." || exit /b 1
if "%~1"=="--worker" (
    cargo build --quiet --release -p mc-agent --bin mc-agent
    if errorlevel 1 exit /b 1
)
cargo build --release -p master-control
set "result=%errorlevel%"
popd
exit /b %result%
