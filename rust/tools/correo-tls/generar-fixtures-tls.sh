#!/usr/bin/env bash
# Genera las fixtures TLS de las pruebas del transporte de correo.
#
# Qué es esto y qué no es:
#
#   - Es una **CA sintética** con cinco certificados de laboratorio, todos con nombres del dominio
#     reservado `.test` o con la dirección de bucle local. No hay ni un dato de una universidad, ni
#     un nombre de host real, ni una clave que proteja nada.
#   - Las claves privadas se publican a propósito: son la clave de un servidor que solo escucha en
#     `127.0.0.1` durante una prueba. Sin ellas no se puede montar el servidor TLS de laboratorio, y
#     no hay nada que proteger: el certificado no lo firma ninguna CA del sistema y el producto no
#     lo acepta (el transporte solo confía en las raíces de `webpki-roots`, y en las de esta CA
#     únicamente cuando la política es la de pruebas).
#   - Los ficheros van en DER, no en PEM: el cliente y el servidor de las pruebas los leen sin un
#     analizador de PEM de por medio, que sería código de más para leer cinco ficheros.
#
# La validez es deliberadamente absurda por arriba (hasta 2125) y por abajo (desde 2000) para que la
# prueba no se ponga en rojo el día que caduque una fixture: la que tiene que caducar es
# `caducado.der`, y esa caduca en 2020 porque es justo lo que se prueba.
#
# Uso:  ./generar-fixtures-tls.sh [directorio]
#       por defecto escribe en rust/fixtures/correo/tls
#
# Requiere `openssl` (probado con OpenSSL 4.1). No forma parte de la compilación ni de la CI: las
# fixtures están versionadas y la CI solo las lee.

set -eu

aqui="$(cd "$(dirname "$0")" && pwd)"
destino="${1:-$aqui/../../fixtures/correo/tls}"
mkdir -p "$destino"
cd "$destino"

temporal="$(mktemp -d)"
trap 'rm -rf "$temporal"' EXIT

extensiones() {
  # $1 = subjectAltName
  cat > "$temporal/ext.cnf" <<EOF
basicConstraints = critical, CA:FALSE
keyUsage = critical, digitalSignature
extendedKeyUsage = serverAuth
subjectAltName = $1
EOF
  echo "$temporal/ext.cnf"
}

clave() {
  # $1 = ruta de la clave en DER (PKCS#8, sin cifrar)
  openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 \
    -out "$temporal/clave.pem" 2>/dev/null
  openssl pkcs8 -topk8 -nocrypt -in "$temporal/clave.pem" \
    -outform DER -out "$1"
}

hoja() {
  # $1 = nombre base, $2 = subjectAltName, $3 = not_before, $4 = not_after
  clave "$1.clave.der"
  openssl req -new -key "$temporal/clave.pem" \
    -subj "/CN=$1.test" -out "$temporal/hoja.csr" 2>/dev/null
  conf="$(extensiones "$2")"
  openssl x509 -req -in "$temporal/hoja.csr" \
    -CA ca.der -CAkey ca.clave.der -CAkeyform DER -CAcreateserial \
    -extfile "$conf" -not_before "$3" -not_after "$4" \
    -outform DER -out "$1.der" 2>/dev/null
}

# 1. La raíz sintética. Es la única que el transporte de pruebas añade a su almacén.
clave ca.clave.der
mv "$temporal/clave.pem" "$temporal/ca.pem"
openssl req -x509 -key "$temporal/ca.pem" -out ca.der -outform DER -sha256 \
  -subj "/CN=Campus sintetica raiz de pruebas" \
  -not_before 20000101000000Z -not_after 21250101000000Z \
  -addext "basicConstraints=critical,CA:TRUE" \
  -addext "keyUsage=critical,keyCertSign,cRLSign" 2>/dev/null

# 2. La hoja buena: bucle local por IP y por nombre, válida hasta 2125.
hoja servidor "IP:127.0.0.1,DNS:localhost" 20000101000000Z 21250101000000Z

# 3. La caducada: firmada por la misma raíz y para el mismo nombre, pero fuera de plazo.
hoja caducado "IP:127.0.0.1,DNS:localhost" 20190101000000Z 20200101000000Z

# 4. La de otro nombre: misma raíz, pero el certificado no dice `127.0.0.1`.
hoja ajeno "DNS:otro.test" 20000101000000Z 21250101000000Z

# 5. La intrusa: la misma dirección, pero la firma otra raíz que el cliente no conoce.
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 \
  -keyout "$temporal/intrusa.pem" -nodes -sha256 \
  -subj "/CN=Otra raiz que nadie pidio" \
  -not_before 20000101000000Z -not_after 21250101000000Z \
  -addext "basicConstraints=critical,CA:FALSE" \
  -addext "keyUsage=critical,digitalSignature" \
  -addext "extendedKeyUsage=serverAuth" \
  -addext "subjectAltName=IP:127.0.0.1,DNS:localhost" \
  -out intruso.der -outform DER 2>/dev/null
openssl pkcs8 -topk8 -nocrypt -in "$temporal/intrusa.pem" -outform DER -out intruso.clave.der

ls -l
