#!/usr/bin/env python3
"""SIM7600 finto per la prova in QEMU: ascolta su un socket unix (la PL011 del Pi emulato) e
risponde ai comandi AT come il modulo vero (manuale SIMCom). Scrive i comandi ricevuti su stderr."""
import socket, sys, threading, time

srv = socket.socket(socket.AF_UNIX)
srv.bind(sys.argv[1]); srv.listen(1)
c, _ = srv.accept()

def tx(s, pausa=0.1):
    time.sleep(pausa); c.sendall(s.encode())

def chiamata_in_arrivo():
    time.sleep(1.0)
    tx('\r\n+CMT: "+393339876543",,"26/12/02,15:00:00+04"\r\nCiao HaikuOS!\r\n')
    tx('\r\nRING\r\n\r\n+CLIP: "+39021234",145,,,,0\r\n', 0.5)

buf = b''
sms = False
while True:
    d = c.recv(256)
    if not d:
        break
    buf += d
    while True:
        if sms:
            if b'\x1a' not in buf:
                break
            testo, buf = buf.split(b'\x1a', 1)
            print('SMS:', testo.decode(), file=sys.stderr, flush=True)
            sms = False
            tx('\r\n+CMGS: 7\r\n\r\nOK\r\n')
            continue
        if b'\r' not in buf:
            break
        riga, buf = buf.split(b'\r', 1)
        riga = riga.decode().strip()
        print('AT:', riga, file=sys.stderr, flush=True)
        if riga == 'AT+CFUN=1':
            tx('\r\nOK\r\n')
        elif riga.startswith('AT+CREG=1'):
            tx('\r\nOK\r\n'); tx('\r\n+CREG: 2\r\n', 0.3); tx('\r\n+CREG: 1\r\n', 0.3)
        elif riga.startswith('AT+CGPS=1'):
            tx('\r\nOK\r\n')
            tx('\r\n+CGPSINFO: 4527.588000,N,00911.130000,E,021226,140005.0,122.1,1.5,90.0\r\n', 0.3)
        elif riga.startswith('AT+CMGS='):
            sms = True
            tx('\r\n> ')
        elif riga.startswith('ATD'):
            tx('\r\nOK\r\n'); tx('\r\nVOICE CALL: BEGIN\r\n', 0.3); tx('\r\nVOICE CALL: END: 000002\r\n', 0.5)
            threading.Thread(target=chiamata_in_arrivo, daemon=True).start()
        else:
            tx('\r\nOK\r\n')  # CSDVC, CLVL e altri
