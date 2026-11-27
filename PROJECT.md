# Settings and configuration sync

> The first brief for sync, kept for its reasoning. Desktops no longer act as servers: the IPTV-Sync Hub replaced that, and `docs/SYNC_HUB.md` describes what is built now.

**Role:** Senior Full-Stack / Cross-Platform Application Architect & Developer

**Task:** Plan and implement a cross-platform Settings & Configuration Sync feature (Client/Server model).

---

### 1. High-Level Objective

I want to implement a **Sync System** so users can configure settings and playlists on a desktop (or future web instance) and automatically push those configurations to TV and mobile clients—eliminating tedious typing with a TV remote control.

---

### 2. Platform Constraints & Roles

* **Desktop (Windows, macOS, Linux):** Can operate as either a **Sync Server** or a **Sync Client** (selectable in Settings). It **cannot** be both simultaneously.

* **Non-Desktop (Android TV, Mobile, etc.):** Operates **strictly as a Sync Client**.

* **Future Scope (Keep Architecture Extensible):** A Dockerized, self-hosted web app will be added in a future phase. It will also be capable of acting as a Sync Server or Sync Client. Ensure the network protocol and data payload schemas account for this future requirement.

---

### 3. Feature Specifications

#### A. Server Functionality & Setup

* **Settings Toggle:** Server mode must be manually enabled in Application Settings.

* **Server Credentials Display:** When enabled, the UI must generate and display:

1. Local IP Address & Port (configurable or default).

2. Auto-generated 4-digit PIN (for initial client authentication/pairing).

* **Data Payload:** The server must host and serve configuration data, including but not limited to:

* Playlists (metadata, URLs, tracks).

* Category visibility and ordering preferences.

* General app settings (suggest any additional settings that make sense to sync).

#### B. Client Functionality & Pairing

* **First-Time Connection:** The user enters the Server IP, Port, and 4-digit PIN into the Client.

* **Data Retrieval Triggers:**

1. **Initial Pairing:** Pulls all configurations immediately upon successful PIN authentication.

2. **App Launch:** Pulls latest configurations on startup.

3. **Manual Trigger:** User-initiated "Refresh / Sync Now" button inside Client Settings.

#### C. Error Handling & Offline Logic

* **Unreachable Server (e.g., Desktop powered off):**

* App must not freeze or hang on startup.

* Implement an explicit timeout and fallback mechanism to use locally cached configuration.

* Provide subtle, non-intrusive UI feedback (e.g., toast notification or status badge: *"Sync server offline. Using local settings."*).

* Auto-retry logic with exponential backoff or quiet degradation.

---

### 4. Required Deliverables (Two-Phase Process)

**Phase 1: Planning & Clarification (DO NOT WRITE CODE YET)**

Before implementing, please review the requirements and provide:

1. **Architecture & Protocol Design:** Proposed network layer (REST endpoints, WebSocket, mDNS for discovery, HTTP/HTTPS) and payload format (JSON schema).

2. **Security & Authentication:** How the 4-digit PIN validates requests and secures tokens/sessions.

3. **Data Conflict Resolution:** How local overrides vs. server updates are handled on the client.

4. **Questions / Edge Cases:** Highlight any ambiguities or additional settings you recommend syncing.

**Phase 2: Implementation**

Once I approve your plan and we resolve all open questions, you will proceed to write the clean, modular implementation.
