# Certificati di prova per web-bridge.py, in $T (si include da `x86/`). Valgono due giorni: scaduti si rifanno, e con
# loro il kernel che li conosce.
T=build/tlstest
if ! openssl x509 -in $T/srv.pem -checkend 7200 >/dev/null 2>&1; then
  rm -f build/web-kernel.ok
  mkdir -p $T
  o() { openssl "$@" >/dev/null 2>&1 || { echo "FALLITO openssl $1"; exit 1; }; }
  o req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout $T/ca.key -out $T/ca.pem -days 2 -subj "/CN=HaikuOS test CA"
  o x509 -in $T/ca.pem -outform DER -out $T/ca.der
  o req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout $T/srv.key -out $T/srv.csr -subj "/CN=dns.haiku.test"
  printf 'subjectAltName=DNS:aggiornamenti.haiku.test,DNS:dns.haiku.test\n' > $T/san.ext
  o x509 -req -in $T/srv.csr -CA $T/ca.pem -CAkey $T/ca.key -CAcreateserial -days 2 -extfile $T/san.ext -out $T/srv.pem
fi
