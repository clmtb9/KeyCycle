Tu es un développeur senior Rust + Front-end léger. Construis le MVP complet d'une application desktop locale avec **Tauri v2** et un **front-end léger (Svelte + TypeScript + Vite)** permettant de configurer, lancer, surveiller et arrêter un serveur proxy **LiteLLM** (`http://localhost:4000`) destiné à être utilisé par l'agent de code **Cline** (`http://localhost:4000/v1`).

### Contexte & contraintes techniques
- **Exécution de LiteLLM :** LiteLLM tourne en local en ligne de commande (`litellm --config <chemin_config> --port 4000`) et est déjà installé dans l'environnement Python de la machine (gère un chemin de binaire configurable, par défaut `litellm`, avec repli ou message d'erreur clair si le binaire est introuvable).
- **Stockage sécurisé des clés API :** Utilise la crate Rust `keyring` pour stocker, vérifier et supprimer les valeurs des clés API directement dans le trousseau sécurisé du système d'exploitation (*Keychain* sur macOS, *Credential Manager* sur Windows, *Secret Service* sur Linux).
  - Les clés API ne doivent **jamais** être écrites en clair dans `config.yaml` ni dans le fichier de configuration JSON de l'application.
  - Génère `api_key: os.environ/<VAR_NAME>` dans `config.yaml` et injecte les secrets lus depuis `keyring` uniquement dans les variables d'environnement du sous-processus `litellm` au démarrage.
- **Configuration par défaut pré-remplie :** Au premier lancement (si aucun fichier de configuration n'existe dans `app_data_dir`), initialise 4 entrées désactivées par défaut prêtes à être activées :
  1. `model_name: code-gratuit` | `gemini/gemini-2.5-flash-lite` | env `GEMINI_API_KEY` | `rpm: 10`
  2. `model_name: code-gratuit` | `mistral/codestral-latest` | env `MISTRAL_API_KEY` | `rpm: 15`
  3. `model_name: code-gratuit` | `groq/openai/gpt-oss-120b` | env `GROQ_API_KEY` | `rpm: 30`
  4. `model_name: code-secours` | `cerebras/gpt-oss-120b` | env `CEREBRAS_API_KEY` | `rpm: 30`
  Avec `router_settings` configuré sur :
  - `routing_strategy: simple-shuffle`
  - `num_retries: 2`
  - `allowed_fails: 3`
  - `cooldown_time: 60`
  - `enable_pre_call_checks: true`
  - `fallbacks: [{ "code-gratuit": ["code-secours"] }]`

### Architecture attendue

1. **Backend Rust (`src-tauri`) :**
   - État partagé thread-safe (`Mutex`) contenant le sous-processus actif (`Child`), son statut (`stopped`, `starting`, `running`, `error`) et le port configuré (`4000` par défaut).
   - Module `secrets.rs` (via `keyring`) pour :
     - enregistrer une clé API (`set_api_key`),
     - vérifier la présence d'une clé (`has_api_key` -> booléen, sans jamais renvoyer la clé brute au front-end après sauvegarde),
     - supprimer une clé (`delete_api_key`),
     - récupérer les paires `(VAR_NAME, secret)` uniquement au moment de lancer le sous-processus `litellm`.
   - Module `config_gen.rs` :
     - persiste les métadonnées des modèles dans `app_data_dir/router_config.json`,
     - génère un fichier `app_data_dir/config.yaml` valide contenant uniquement les entrées activées et leurs règles de routage/fallbacks.
   - Commandes Tauri (`#[tauri::command]`) :
     - `get_config()` (renvoie la config + l'état `has_key` pour chaque variable d'env),
     - `save_config(config)`,
     - `set_api_key(env_var, value)`,
     - `delete_api_key(env_var)`,
     - `start_proxy()` : vérifie qu'au moins un modèle actif possède une clé enregistrée, vérifie si le port `4000` est libre (`TcpListener::bind`), génère `config.yaml`, démarre `litellm` avec `.envs(...)`, et lit `stdout` / `stderr` dans des tâches asynchrones pour émettre des événements Tauri (`proxy-log`, `proxy-status`),
     - `stop_proxy()` : arrête proprement le processus enfant et met à jour l'état,
     - `check_health()` : interroge `http://localhost:<port>/health/liveliness` (ou `/health`) et renvoie l'état réel du serveur.
   - Nettoyage automatique : intercepte `RunEvent::ExitRequested` (et la fermeture de fenêtre) pour tuer proprement le processus `litellm` actif afin qu'aucun processus orphelin ne subsiste.
   - Permissions explicites Tauri v2 configurées dans `src-tauri/capabilities/default.json`.

2. **Front-end léger (`src/`) :**
   - Interface sobre, réactive, compacte et orientée productivité :
     - **Header :** badge d'état en direct (`Arrêté` / `Démarrage` / `Actif`), affichage du port (`4000`), bouton principal *Démarrer / Arrêter*, et bouton *Copier `http://localhost:4000/v1`* avec feedback visuel.
     - **Panneau Fournisseurs & Fallbacks :**
       - liste des entrées (pré-remplies + possibilité d'en ajouter ou supprimer),
       - interrupteur *Actif / Inactif*,
       - affichage de l'alias (`code-gratuit` / `code-secours`), du modèle LiteLLM et du `rpm`,
       - champ de saisie masqué (`type="password"`) pour enregistrer ou remplacer la clé API dans le trousseau OS, avec badge « Clé enregistrée » et bouton de suppression,
       - section claire pour visualiser/modifier l'ordre des `fallbacks`.
     - **Console Logs en direct :**
       - flux temps réel des sorties `stdout`/`stderr`,
       - auto-scroll désactivable, bouton *Effacer*,
       - bouton de filtre rapide « Erreurs & Bascules uniquement » isolant les lignes contenant `429`, `RateLimit`, `cooldown`, `fallback` ou `Error`.

### Livrables et ordre d'exécution
1. Affiche d'abord l'arborescence complète du projet (`package.json`, `Cargo.toml`, `tauri.conf.json`, `capabilities/default.json`, modules Rust et composants front-end).
2. Implémente ensuite l'intégralité des fichiers nécessaires sans laisser de code tronqué ou de `TODO` bloquants.
3. Termine par les commandes exactes pour installer les dépendances, lancer l'app en développement (`cargo tauri dev`), compiler le binaire final (`cargo tauri build`) et la brancher dans Cline (`OpenAI Compatible`, `http://localhost:4000/v1`, modèle `code-gratuit`).