# KeyCycle V2 (LiteLLM Local Router pour Cline)

Application desktop légère construite avec **Tauri v2** et un front-end léger pour configurer, lancer, surveiller et arrêter un proxy **LiteLLM** en local (`http://localhost:4001`).

La V2 utilise une identité d'application et un trousseau distincts de la version précédente, ainsi que le port 4001. Elle ne modifie pas la configuration ni les clés de l'application existante : il faut renseigner à nouveau les clés dans la V2.

Conçue spécifiquement pour le codage en mode agentique avec **Cline**, l'application fait tourner automatiquement plusieurs clés API gratuites avec équilibrage de charge, gestion du *cooldown* et bascule automatique (*fallback*) en cas d'erreur de quota (`429 Too Many Requests`).

---

## Fonctionnalités principales

* **Contrôle en un clic :** Démarrage, arrêt et redémarrage propre du serveur proxy LiteLLM depuis une interface légère.
* **Rotation & Fallbacks automatiques :** Regroupe plusieurs fournisseurs gratuits sous un même alias de modèle (`code-gratuit`) et bascule automatiquement vers un modèle de secours (`code-secours`) en cas de limite de requêtes atteinte (`429`).
* **Vérification des modèles :** Interroge les catalogues API des fournisseurs, signale les modèles ou clés invalides avant lancement et recommande sans l'appliquer un modèle mieux orienté programmation.
* **Sécurité des clés API (Trousseau système) :** Les clés API sont enregistrées dans le trousseau sécurisé de votre système d'exploitation (*Keychain* sur macOS, *Credential Manager* sur Windows, *Secret Service* sur Linux) via la crate Rust `keyring`. Elles ne sont **jamais** écrites en clair dans `config.yaml`, mais injectées dynamiquement dans les variables d'environnement du processus `litellm` au démarrage.
* **Console de logs filtrée en direct :** Suivi temps réel des appels API avec filtre rapide sur les erreurs `429`, les mises en *cooldown* et les bascules de modèles, avec copie du journal dans le presse-papiers.
* **Suivi des appels :** Affiche le dernier modèle sollicité, les erreurs simplifiées et les derniers en-têtes de quota reçus des fournisseurs. Ces valeurs sont des instantanés, pas un solde en temps réel ; les quotas non communiqués restent inconnus.
* **Cycle de vie propre :** Vérifie la disponibilité du port `4001` avant le lancement, masque la fenêtre console LiteLLM sous Windows et arrête son sous-processus à la fermeture.
* **Intégration Cline immédiate :** Bouton de copie rapide de l'URL locale (`http://localhost:4001/v1`). Cline peut continuer à afficher l'alias configuré plutôt que le modèle réellement utilisé.

---

## Configuration par défaut pré-remplie

Au premier lancement, l'application initialise un profil prêt à l'emploi basé sur 4 fournisseurs gratuits :

| Alias dans Cline | Fournisseur | Modèle LiteLLM | Variable d'environnement | RPM indicatif | Rôle |
| :--- | :--- | :--- | :--- | :--- | :--- |
| `code-gratuit` | Google AI Studio | `gemini/gemini-2.5-flash-lite` | `GEMINI_API_KEY` | 10 | Pool principal (rotation) |
| `code-gratuit` | Mistral AI | `mistral/codestral-latest` | `MISTRAL_API_KEY` | 15 | Pool principal (rotation) |
| `code-gratuit` | Groq | `groq/openai/gpt-oss-120b` | `GROQ_API_KEY` | 30 | Pool principal (rotation) |
| `code-secours` | Cerebras | `cerebras/gpt-oss-120b` | `CEREBRAS_API_KEY` | 30 | Fallback en cas de saturation |

> **Note :** Il vous suffit de renseigner les clés API que vous possédez et d'activer les entrées correspondantes dans l'interface. Les entrées désactivées ne sont pas incluses dans le `config.yaml` généré.

---

## Architecture du projet

```text
litellm-desktop-router/
├── src/                        # Front-end léger (Svelte / TypeScript + Vite)
│   ├── components/             # Header statut, gestionnaire de clés/fallbacks, console logs
│   └── App.svelte              # Vue principale et écoute des événements Tauri
├── src-tauri/                  # Backend natif Rust (Tauri v2)
│   ├── capabilities/
│   │   └── default.json        # Permissions explicites Tauri v2
│   └── src/
│       ├── main.rs             # Point d'entrée et nettoyage à la fermeture (ExitRequested)
│       ├── commands.rs         # Commandes invoke (start, stop, health, config, secrets)
│       ├── config_gen.rs       # Génération du config.yaml (os.environ/...)
│       └── secrets.rs          # Lecture/écriture sécurisée dans le trousseau OS (keyring)
├── package.json
└── README.md
```

---

## Prérequis

1. **Python 3.10+** et **LiteLLM Proxy** installés sur votre machine :
   ```bash
   uv tool install 'litellm[proxy]'
   # ou : pip install 'litellm[proxy]'
   ```
   Le suivi des appels et des quotas a été testé avec LiteLLM 1.113.1 ; les versions plus anciennes peuvent ne pas prendre en charge les callbacks nécessaires.
2. **Rust & prérequis système Tauri v2** (pour compiler ou lancer en mode développement).
3. Au moins une clé API gratuite (Google AI Studio, Mistral AI, Groq ou Cerebras).

---

## Installation et lancement (Développement)

```bash
# 1. Installer les dépendances front-end
npm install

# 2. Lancer l'application desktop en mode développement
cargo tauri dev
```

Pour un build isolé sous Windows, indiquez `frontendDist` comme chemin relatif au dossier `src-tauri` : un chemin absolu avec une lettre de lecteur peut être interprété comme une URL et empêcher l'interface de se charger.

---

## Connecter l'application à Cline (VS Code)

1. Ouvrez **KeyCycle V2**, renseignez vos clés API dans le panneau **Fournisseurs** et cliquez sur **Démarrer**.
2. Cliquez sur **Copier l'URL Cline** (`http://localhost:4001/v1`).
3. Dans VS Code, ouvrez les paramètres de **Cline** (*Settings*) :
   * **API Provider :** `OpenAI Compatible`
   * **Base URL :** `http://localhost:4001/v1`
   * **API Key :** `sk-local` (n'importe quelle valeur non vide)
   * **Model ID :** `code-gratuit`
4. Lancez une tâche dans Cline : les requêtes passent désormais par votre proxy local avec bascule automatique en cas de limite de quota.

---

## Sécurité

* Aucune clé API n'est stockée dans le dépôt Git ni dans le fichier `config.yaml` généré (`api_key: os.environ/<NOM_VARIABLE>`).
* Les secrets sont conservés dans le gestionnaire d'identifiants natif de votre système d'exploitation et transmis uniquement en mémoire aux variables d'environnement du processus enfant `litellm`.