# La copia da pubblicare di «Il linguaggio delle app» (elementi.html): senza commenti né nomi, coi caratteri di Google.
# python3 design/banco/pagina.py  → design/banco/vere/pagina/ (i file da dare a publish_files)
import os, re, shutil
B = os.path.dirname(os.path.abspath(__file__)) + '/'; P = B + 'vere/pagina/'
shutil.rmtree(P, ignore_errors=True); os.makedirs(P)
def scrivi(nome, s):
    if nome.endswith('.css'): s = re.sub(r'/\*.*?\*/', '', s, flags=re.S)
    else: s = re.sub(r'<!--.*?-->\n?', '', '\n'.join(l for l in s.split('\n') if not l.lstrip().startswith('//')), flags=re.S)
    assert 'Ivan' not in s, nome; open(P + nome, 'w').write(re.sub(r'\n\s*\n+', '\n', s).strip() + '\n')
leggi = lambda f: open(B + f).read()
scrivi('tokens.css', re.sub(r'@font-face \{[^}]*\}\n?', '', leggi('../manuale/tokens.css')).replace("'Source Serif 4'", "'Source Serif 4', 'Source Serif 4 Variable'"))
for f in ('../manuale/tavole.css', '../manuale/componenti.css', '../manuale/icone.js', 'linguaggio.css', 'linguaggio.js', 'elementi.css', 'elementi.js'): scrivi(os.path.basename(f), leggi(f))
scrivi('app-domani.js', leggi('app-domani.html').split('<script>')[1].split('const TAVOLE')[0])
scrivi('index.html', leggi('elementi.html').replace('../manuale/', '').replace('<link rel="stylesheet" href="tokens.css">', '<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=Inter:wght@100..900&family=JetBrains+Mono:wght@400;500;600&family=Source+Serif+4:ital,wght@0,400..700;1,400&display=swap"><link rel="stylesheet" href="tokens.css">'))
for f in sorted(os.listdir(P)): print(f, os.path.getsize(P + f))
