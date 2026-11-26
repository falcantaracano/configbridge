@echo off
rem Usage: run.cmd <rust-crate-dir>
if "%~1"=="" (echo Usage: run.cmd ^<rust-crate-dir^> & exit /b 2)
call mvn -q compile || exit /b 1
java -cp "target\classes;target\lib\*" es.trading.oracle.Oracle "%~1\conformance\cases" "%~1\conformance\java.tsv"
