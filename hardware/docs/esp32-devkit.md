# ESP32 DevKit V1 — fiche technique et brochage

Documentation pour la carte **ESP32 DevKit V1** (modèle 30 ou 38 broches, basé sur le module **ESP-WROOM-32**), avec recommandations de câblage pour un **module relais** et un driver pas-à-pas **DRV8825**.

---

## 1. Caractéristiques générales

| Paramètre               | Valeur                                              |
|-------------------------|-----------------------------------------------------|
| MCU                     | Xtensa LX6 dual-core, jusqu'à **240 MHz**           |
| Flash                   | 4 MB (typique)                                      |
| SRAM                    | 520 KB                                              |
| Wi-Fi                   | 802.11 b/g/n (2.4 GHz)                              |
| Bluetooth               | BT 4.2 + BLE                                        |
| GPIO totaux             | 34 (numérotés GPIO0–GPIO39, mais pas tous exposés)  |
| GPIO exposés DevKit V1  | **25 utilisables** (sur les 30 ou 38 broches)       |
| ADC                     | 18 canaux 12 bits (SAR ADC1 + ADC2)                 |
| DAC                     | 2 × 8 bits (GPIO25, GPIO26)                         |
| Touch                   | 10 entrées capacitives                              |
| PWM (LEDC)              | 16 canaux indépendants, fréquence/résolution config |
| UART / SPI / I²C / I²S  | Multiples instances, mappables sur (presque) toute broche |
| Tension d'alimentation  | **5 V** via USB ou pin VIN ; **3.3 V** régulé interne |
| Tension logique GPIO    | **3.3 V** (⚠️ **PAS 5 V tolérant**)                |
| Courant max par GPIO    | **40 mA** absolu, **20 mA** recommandé              |
| Courant total tous GPIO | ~200 mA cumulés                                     |
| Courant régulateur 3.3V | ~600 mA (selon AMS1117 du DevKit)                   |

---

## 2. Brochage DevKit V1 (38 broches)

```
                     ┌──────────────┐
              EN ────┤ EN     GPIO23├──── MOSI / I2C-SDA possible
       (ADC1) GPIO36 ┤ VP     GPIO22├──── I2C-SCL (par défaut)
       (ADC1) GPIO39 ┤ VN     GPIO1 ├──── TX0 (USB serial — à éviter)
       (ADC1) GPIO34 ┤ 34     GPIO3 ├──── RX0 (USB serial — à éviter)
       (ADC1) GPIO35 ┤ 35     GPIO21├──── I2C-SDA (par défaut)
       (ADC1) GPIO32 ┤ 32     GND   ├──── GND
       (ADC1) GPIO33 ┤ 33     GPIO19├──── MISO
        (DAC) GPIO25 ┤ 25     GPIO18├──── SCK
        (DAC) GPIO26 ┤ 26     GPIO5 ├──── ⚠ strapping (HIGH au boot)
              GPIO27 ┤ 27     GPIO17├──── TX2
              GPIO14 ┤ 14     GPIO16├──── RX2
              GPIO12 ┤ 12     GPIO4 ├──── 
             GND ────┤ GND    GPIO0 ├──── ⚠ strapping (BOOT button)
              GPIO13 ┤ 13     GPIO2 ├──── ⚠ strapping + LED interne
            (Flash) D2 ┤ D2   GPIO15├──── ⚠ strapping
            (Flash) D3 ┤ D3   D1    ├──── (Flash — ne pas utiliser)
            (Flash) CMD┤ CMD  D0    ├──── (Flash — ne pas utiliser)
                  5V ──┤ 5V   CLK   ├──── (Flash — ne pas utiliser)
                     └──────────────┘
```

> Sur les DevKit **30 broches**, les GPIO9, GPIO10, GPIO11 (D2/D3/CMD) et GPIO6/7/8 ne sont pas sortis : c'est volontaire car ils sont **réservés à la flash interne** — ne **jamais** les utiliser.

---

## 3. Classification des broches

### ✅ Broches sûres à utiliser (entrée/sortie sans précaution)

`GPIO4, GPIO13, GPIO14, GPIO16, GPIO17, GPIO18, GPIO19, GPIO21, GPIO22, GPIO23, GPIO25, GPIO26, GPIO27, GPIO32, GPIO33`

### ⚠️ Broches "strapping" (à éviter sauf si on sait ce qu'on fait)

| GPIO | Rôle au boot                              | Risque                                  |
|------|-------------------------------------------|-----------------------------------------|
| 0    | Mode boot (0 = flash, 1 = run)            | Si tiré à GND au boot → reste en flash mode |
| 2    | Doit être LOW ou flottant au boot         | Tirer à HIGH empêche le démarrage       |
| 5    | Doit être HIGH au boot                    | Tirer à LOW perturbe le boot            |
| 12   | Sélection tension flash (0 = 3.3 V, 1 = 1.8 V) | HIGH au boot peut bricker la flash    |
| 15   | Active log debug au boot                  | LOW au boot supprime les logs           |

> Règle : pour le DRV8825 et un relais, **éviter ces broches** — il y a 15 GPIO sûrs disponibles.

### ⛔ Broches **input only** (pas de sortie possible)

`GPIO34, GPIO35, GPIO36 (VP), GPIO39 (VN)` — utilisables seulement en INPUT, pas de pull-up/pull-down internes. Idéales pour des entrées analogiques ou capteurs.

### ⛔ Broches réservées à la flash SPI interne

`GPIO6, GPIO7, GPIO8, GPIO9, GPIO10, GPIO11` — **ne jamais utiliser**, même si exposées sur certaines variantes. Toucher à ces broches plante la carte.

### 📡 ADC1 vs ADC2

- **ADC1** (`GPIO32, 33, 34, 35, 36, 39`) : utilisable n'importe quand.
- **ADC2** (`GPIO0, 2, 4, 12, 13, 14, 15, 25, 26, 27`) : **désactivé quand le Wi-Fi est actif**. Préférer ADC1 si Wi-Fi utilisé.

---

## 4. Alimentation

| Pin       | Description                                        |
|-----------|----------------------------------------------------|
| **VIN / 5V** | Entrée 5 V (ou sortie quand alimenté en USB).   |
| **3V3**   | Sortie du régulateur AMS1117 (~600 mA max).        |
| **GND**   | Masse commune. Plusieurs broches GND sur la carte. |
| **EN**    | Reset matériel (active LOW). Tirer à GND = reset.  |

> ⚠️ Ne **pas** alimenter en 3.3V si on alimente déjà via USB.
> ⚠️ Le régulateur de la DevKit est **fragile** (AMS1117) → ne pas tirer plus de ~500 mA. Pour un relais, alimenter le module relais **séparément en 5 V** (pas via 3V3).

---

## 5. Pilotage d'un module relais

### Recommandations électriques

- Un relais 5 V "type SRD-05VDC" tire **70 – 90 mA** sur la bobine → **ne pas alimenter via le régulateur 3V3** de l'ESP32.
- Le module relais a une entrée IN qui se contente d'un signal logique → **3.3 V suffisent** pour la plupart des modules opto-isolés.
- Vérifier si le module est **active LOW** (le plus courant) ou active HIGH. La majorité des modules chinois sont **active LOW** : IN=0 → relais fermé.
- Pour isolation maximale, choisir un module **avec opto-coupleur** et alimenter VCC du module en 5 V externe, en laissant le jumper "JD-VCC / VCC" séparé.

### Câblage proposé (1 relais)

```
ESP32                Module relais (1 canal opto)
-----                -----------------------------
GPIO13 ───────────── IN
5V (VIN) ─────────── VCC          (alim bobine)
GND ──────────────── GND
                     │
                     ├── COM ─── (ligne commune)
                     ├── NO  ─── (charge à commander)
                     └── NC  ─── (non utilisé)
```

> Si le module a un jumper **JD-VCC / VCC séparable** : retirer le jumper, alimenter **JD-VCC en 5 V** et **VCC en 3.3 V** (côté logique opto). Cela isole complètement la masse de la bobine de la masse ESP32.

### Code minimal

```cpp
const uint8_t RELAY_PIN = 13;

void setup() {
  pinMode(RELAY_PIN, OUTPUT);
  digitalWrite(RELAY_PIN, HIGH);  // module active LOW : HIGH = ouvert
}

void loop() {
  digitalWrite(RELAY_PIN, LOW);   // ferme
  delay(2000);
  digitalWrite(RELAY_PIN, HIGH);  // ouvre
  delay(2000);
}
```

---

## 6. Pilotage d'un DRV8825

> Voir `docs/driver.md` pour le détail microstepping / Vref / table MS du DRV8825.

### Particularités côté ESP32

- Le DRV8825 fonctionne en **2.5 – 5.25 V logique** → **3.3 V de l'ESP32 suffisent**, pas besoin de level shifter.
- Le DRV8825 supporte des fréquences STEP jusqu'à **250 kHz**. L'ESP32 peut générer ces impulsions via **LEDC (PWM matériel)** ou **MCPWM** sans charger le CPU.
- Pour les rampes accel/décel, la lib **AccelStepper** fonctionne, mais pour des résolutions élevées + smoothness optimale, regarder **FastAccelStepper** (utilise les timers hardware ESP32, jusqu'à 200 kHz STEP sans jitter).

### Câblage proposé

| ESP32 GPIO | Pin DRV8825 | Notes                                                     |
|------------|-------------|-----------------------------------------------------------|
| GPIO25     | STEP        | Capable de PWM hardware (LEDC) — bon choix pour STEP      |
| GPIO26     | DIR         | Sortie standard                                           |
| GPIO27     | ENABLE      | Active LOW. Mettre LOW pour activer le moteur             |
| GPIO14     | MS1         | Sélection microstepping                                   |
| GPIO12     | MS2         | ⚠️ Strapping — **éviter** ; remplacer par GPIO33          |
| GPIO33     | MS2         | (recommandé à la place de GPIO12)                         |
| GPIO32     | MS3         | Sélection microstepping                                   |
| GPIO16     | RESET       | Tirer à HIGH au boot (sinon le DRV reste en reset)        |
| GPIO17     | SLEEP       | Tirer à HIGH au boot (souvent jumper RST↔SLP sur le PCB)  |
| GPIO34     | FAULT       | **Input only**, lire l'état (LOW = défaut)                |
| 3V3        | VDD logique | Si broche VDD séparée — sinon ignorer (DRV8825 auto-alim) |
| GND        | GND logique | Commun avec masse alim moteur                             |

### Schéma simplifié

```
ESP32                         DRV8825
-----                         -------
GPIO25 ─────────────────────── STEP
GPIO26 ─────────────────────── DIR
GPIO27 ─────────────────────── EN     (LOW = actif)
GPIO14 ─────────────────────── MS1
GPIO33 ─────────────────────── MS2
GPIO32 ─────────────────────── MS3
GPIO16 ─────────────────────── RESET  (HIGH = run)
GPIO17 ─────────────────────── SLEEP  (HIGH = run)
GPIO34 ─────────────────────── FAULT  (input only)
GND ────────────────────────── GND (logique)

Alim moteur 12–24 V ─────────── VMOT
GND alim ───────────────────── GND   (commun ESP32)
+ condo 100 µF entre VMOT et GND (impératif)
NEMA17 bobines ─────────────── A1/A2/B1/B2
```

> Astuce : si on a peu de broches dispo, on peut **figer le microstepping en hardware** (jumpers MS1/MS2/MS3 vers 3.3V ou GND directement) et libérer 3 GPIO. Le DRV8825 n'a pas besoin de changer de mode en cours de route pour la plupart des applications.

### Code minimal (LEDC pour STEP fluide)

```cpp
const uint8_t STEP_PIN = 25;
const uint8_t DIR_PIN  = 26;
const uint8_t EN_PIN   = 27;
const uint8_t RST_PIN  = 16;
const uint8_t SLP_PIN  = 17;

const uint8_t LEDC_CHANNEL = 0;
const uint8_t LEDC_RES     = 8;       // 8 bits
const uint32_t STEP_FREQ   = 2000;    // Hz → 2000 pas/s

void setup() {
  pinMode(DIR_PIN, OUTPUT);
  pinMode(EN_PIN,  OUTPUT);
  pinMode(RST_PIN, OUTPUT);
  pinMode(SLP_PIN, OUTPUT);

  digitalWrite(RST_PIN, HIGH);
  digitalWrite(SLP_PIN, HIGH);
  digitalWrite(EN_PIN,  LOW);   // active driver
  digitalWrite(DIR_PIN, HIGH);

  ledcSetup(LEDC_CHANNEL, STEP_FREQ, LEDC_RES);
  ledcAttachPin(STEP_PIN, LEDC_CHANNEL);
  ledcWrite(LEDC_CHANNEL, 128); // duty 50% → train d'impulsions continu
}

void loop() {
  // Pour stopper : ledcWrite(LEDC_CHANNEL, 0);
  // Pour changer la vitesse : ledcChangeFrequency(LEDC_CHANNEL, newHz, LEDC_RES);
}
```

---

## 7. Proposition complète : relais + DRV8825 sur la même ESP32

Allocation cohérente, en évitant les broches strapping et input-only :

| Fonction        | GPIO       | Notes                                  |
|-----------------|------------|----------------------------------------|
| Relais IN       | **GPIO13** | Sortie standard, pas strapping         |
| DRV8825 STEP    | **GPIO25** | DAC1 mais aussi PWM/LEDC — OK ici      |
| DRV8825 DIR     | **GPIO26** | DAC2 mais aussi GPIO simple            |
| DRV8825 EN      | **GPIO27** | OK                                     |
| DRV8825 MS1     | **GPIO14** | OK                                     |
| DRV8825 MS2     | **GPIO33** | OK (ADC1 dispo si besoin)              |
| DRV8825 MS3     | **GPIO32** | OK                                     |
| DRV8825 RESET   | **GPIO16** | OK                                     |
| DRV8825 SLEEP   | **GPIO17** | OK                                     |
| DRV8825 FAULT   | **GPIO34** | Input only (parfait pour lecture)      |
| (libre — capteur ADC) | GPIO35, GPIO36, GPIO39 | Input only, ADC1   |
| (libre — I²C OLED)    | GPIO21 (SDA) / GPIO22 (SCL) | Bus I²C par défaut |
| (libre — UART)        | GPIO16/17 → si pas utilisés en RST/SLP, sinon UART2 |

> Si on veut aussi un écran I²C ou un capteur, GPIO21/22 restent dispos sans toucher à ce schéma.
> Si on veut figer les microsteps en hardware (jumpers sur le PCB du DRV8825) : on libère **GPIO14, GPIO33, GPIO32** pour autre chose (boutons, encodeur, fins de course).

### Note alimentation

- ESP32 et DRV8825 partagent **GND**.
- VMOT du DRV8825 est alimenté **séparément** (12–24 V) — **pas via le 5 V de l'ESP32**.
- La bobine du relais est alimentée par le 5 V (VIN) de l'ESP32 si l'USB fournit assez de courant, sinon **alim 5 V externe** dédiée pour le relais.
- **Toujours connecter les masses ensemble** (ESP32 GND, alim moteur GND, alim relais GND).

---

## 8. Pièges fréquents

- **Boot bloqué** : un capteur ou un relais qui tire GPIO0, 2, 12 ou 15 dans un état contraire au boot. Mettre une résistance série (1 kΩ) ou changer de broche.
- **Flash corrompue** : avoir touché à GPIO6–11. Reflasher le firmware sera nécessaire si la flash est endommagée.
- **Reset au démarrage du moteur** : pic de courant qui fait chuter le 3.3V. Mettre un condensateur 470 µF près du DRV8825 ET un 10 µF près de l'ESP32. Idéalement, alimenter l'ESP32 par une source 5V séparée du moteur.
- **Wi-Fi qui plante quand on lit ADC** : la lecture est sur ADC2. Migrer sur ADC1 (GPIO32–39).
- **Moteur "vibre" sans tourner** : une des bobines est mal câblée — vérifier l'appairage A1/A2 et B1/B2 avec un ohmmètre (les deux fils d'une même bobine ont une résistance de quelques ohms entre eux).
