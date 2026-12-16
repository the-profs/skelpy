#!/bin/sh
# The certificates of the tests of TLS to a database, written to a folder: an authority made for the tests (ca.pem),
# a certificate it gives the server for db.skelpy.test, a name of this machine that /etc/hosts gives, and not for
# 127.0.0.1 (server.pem, server.key), and another authority, which
# gave nothing the server holds (other.pem). They are made anew each time, and last a day.
set -eu
dir="$1"
mkdir -p "$dir"
cd "$dir"
openssl req -x509 -newkey rsa:2048 -nodes -keyout ca.key -out ca.pem -days 1 -subj "/CN=Skelpy Test CA" 2>/dev/null
openssl req -newkey rsa:2048 -nodes -keyout server.key -out server.csr -subj "/CN=db.skelpy.test" 2>/dev/null
printf 'subjectAltName=DNS:db.skelpy.test\nbasicConstraints=CA:FALSE\nextendedKeyUsage=serverAuth\n' > server.cnf
openssl x509 -req -in server.csr -CA ca.pem -CAkey ca.key -CAcreateserial -out server.pem -days 1 -extfile server.cnf 2>/dev/null
openssl req -x509 -newkey rsa:2048 -nodes -keyout other.key -out other.pem -days 1 -subj "/CN=Another CA" 2>/dev/null
chmod 600 server.key
