# Microcodici della GPU Adreno 320 (Nexus 7 2013)

- Di Qualcomm, chiusi, senza firma: sono i due programmi di chi legge i comandi della GPU (`a300_pm4.fw` li esegue, `a300_pfp.fw` li legge in anticipo). Qui non si guardano dentro: la prima parola è una versione, il resto si copia nella GPU così com'è.
- Origine: linux-firmware (https://gitlab.com/kernel-firmware/linux-firmware), commit `69bc1ab24120d05e10f9a223f7ef49a517d0cbf1`, cartella `qcom/`, file non modificati. Scaricati il 22/12/2026.
- Licenza: `LICENSE.qcom` (e `NOTICE.qcom`). Si possono ridistribuire in forma binaria con questo testo accanto, per girare su macchine col chip di Qualcomm; vietato smontarli, e non passano sotto la licenza di HaikuOS.
- Impronte (SHA-256): `a300_pm4.fw` 9220 byte, `f78c57e879e96a2c0ceeea31dbd30f7f1d4526f9c876e80481c654f08daaecd3`; `a300_pfp.fw` 1156 byte, `b6e66400d46d52dc343d370b94362d564a765994bda47dc026961dd47a9ca7a9`.
