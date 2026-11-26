# Windows values (included when OS=Windows_NT). Adjust the path if Git is installed elsewhere.
SHELL := C:/PROGRA~1/Git/bin/bash.exe
PY    := python
# Java classpath separator (java.exe is native Windows even if the shell is bash).
SEP   := ;
# Avoids the "Access denied" warning when incremental compilation ends (antivirus).
export CARGO_INCREMENTAL := 0
