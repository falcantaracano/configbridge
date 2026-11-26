#!/bin/sh
# Usage: ./run.sh <rust-crate-dir>
[ -n "$1" ] || { echo "Usage: $0 <rust-crate-dir>"; exit 2; }
mvn -q compile || exit 1
java -cp "target/classes:target/lib/*" es.trading.oracle.Oracle "$1/conformance/cases" "$1/conformance/java.tsv"
