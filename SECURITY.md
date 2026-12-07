# Sicurezza

## Segnalare una vulnerabilità

Se trovi un problema di sicurezza, **non aprire una segnalazione pubblica**. Usa
la segnalazione privata delle vulnerabilità della piattaforma che ospita il
repository (per esempio «Report a vulnerability» nella scheda Security), così il
problema si può correggere prima di renderlo noto.

Indica, se puoi: la versione o il commit, come riprodurre il problema, che cosa
permette di fare e, se ne hai una, una proposta di correzione.

> **In English.** Please do not open a public issue for security problems: use
> the hosting platform's private vulnerability reporting instead.

## Versioni seguite

Si correggono i problemi sull'ultima versione del ramo principale.

## Note per chi installa

- L'**amministrazione** va protetta con una password (`scandaglio password`): se
  ne salva solo l'impronta Argon2id, le sessioni scadono e i tentativi sbagliati
  sono rallentati. Senza password resta aperta solo su un indirizzo locale; con
  `admin.allow_remote = true` non mostra nulla finché la password non c'è. Meglio
  comunque lasciarla su una rete fidata (con Docker, `SCANDAGLIO_ADMIN_ALLOW`).
- Le **chiavi delle API** (panoramica AI) si scrivono nella configurazione, che
  viene salvata leggibile solo dal proprietario, o si leggono da una variabile
  d'ambiente; non finiscono nei registri.
- Le pagine dei **pacchetti offline** sono servite con una Content Security
  Policy che non permette richieste verso altri siti.
