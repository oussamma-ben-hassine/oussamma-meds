# Oussamma Meds (`meds.oussamma.tn`)

Application **standalone** de l'écosystème **`oussamma.tn`** (Rust `Axum` + SQLite WAL + React/TypeScript/Vite + **APK Android Capacitor**), conçue pour les personnes âgées et patients atteints de **Parkinson** ayant des horaires de médicaments très précis, avec suivi famille en temps réel et alertes de retard.

## Fonctionnalités V1

- **Interface Senior accessible (Français + Arabe RTL + synthèse vocale)** :
  - Grande horloge en direct, compte à rebours vers la prochaine prise.
  - Carte prioritaire géante avec **photo réelle du médicament**, **quantité/dosage**, **consignes claires**, **lecture vocale audio** (FR / AR) et un **très grand bouton vert « J’AI PRIS CE MÉDICAMENT »**.
  - Frise visuelle explicative de la journée (**Matin / Midi / Après-midi / Soir**).
- **Configuration précise des médicaments (spécial Parkinson)** :
  - Prise ou import de **photo** de la boîte/comprimé (compressée automatiquement).
  - **Générateur d'intervalles** (ex: toutes les 3h30 à partir de 07:00 → 5 prises générées automatiquement).
  - Délai de grâce configurable par médicament (5 à 45 min) avant alerte aux proches.
- **Compte unifié à double rôle + Super-Admin** :
  - Chaque compte peut gérer ses propres prises **et** suivre **un ou plusieurs proches** (via code d'invitation `MED-XXXX` ou invitation e-mail SSO).
  - Permissions configurables par proche : lecture seule ou gestion des médicaments + alertes de retard.
  - **Super-Admin** : vue globale sur tous les comptes, plannings, médicaments, alertes actives, SSO et configuration IA.
- **Alertes de retard & Suivi en temps réel** :
  - Détection automatique toutes les 30 secondes sur le serveur (dans le fuseau horaire du patient).
  - Notifications **Web Push (VAPID)** + **SSE temps réel** + **notifications locales Android** avec **bouton d’appel direct (`tel:`)** et confirmation de la prise après appel.
  - **Rapport Neurologue imprimable** sur 14 jours (% de prises à l’heure ±15 min, décalage moyen, journal détaillé).
- **Application Android téléchargeable (`.apk`)** :
  - Téléchargeable directement depuis `https://meds.oussamma.tn/api/download/apk` et depuis l’onglet **App & Alertes**.
  - Alarmes locales exactes Android programmées sur 7 jours (fonctionne même hors-ligne), synthèse vocale native, et connexion SSO via deep-link `tn.oussamma.meds://auth`.
- **SSO & Configuration IA `oussamma.tn` (prêt pour V2)** :
  - Connexion OpenID Connect + PKCE `S256` avec `https://oussamma.tn`.
  - Synchronisation automatique du thème (`oussamma.tn/api/bootstrap`) et de la configuration IA (`/api/admin/ecosystem-sync`) prête pour les fonctionnalités IA de la V2 (scan d'ordonnance par photo, analyse des horaires Parkinson).

## Configuration SSO sur `oussamma.tn`

1. Dans `oussamma.tn` Backoffice → **Serveur OpenID (SSO)**, créez un client OIDC :
   - **Nom** : `Oussamma Meds`
   - **URI de redirection** : `https://meds.oussamma.tn/api/auth/sso/oussamma/callback`
   - **Rôles autorisés** : tous les rôles (pour permettre à votre père, vos proches et vous de vous connecter).
2. *(Optionnel pour la config IA V2)* : utilisez ou créez un client OIDC réservé au rôle `super-admin` et renseignez-le dans **Super-Admin → Client Sync** (ou `OUSSAMMA_SYNC_CLIENT_ID` / `OUSSAMMA_SYNC_CLIENT_SECRET`).

## Développement local

```bash
# 1. Frontend
cd frontend && npm install && npm run build

# 2. Backend (port 8098)
cd ../backend && ALLOW_DEV_SANDBOX=true cargo run
```
