# Pilotage d'un NEMA17 — A4988 / DRV8825 / TMC2130 / TMC2208 / TMC2209

Ce document résume le fonctionnement des broches **MS1 / MS2 / MS3** (ou équivalentes), le **brochage complet**, les **plages de tension/courant**, et les broches de contrôle **ENABLE / RESET / SLEEP** pour les drivers les plus courants utilisés avec un moteur pas-à-pas NEMA17.

> NEMA17 désigne uniquement la taille du flasque du moteur (1.7" × 1.7"), pas ses caractéristiques électriques. La plupart des NEMA17 ont **200 pas/tour** (1.8°/pas) et un courant nominal compris entre **0.4 A et 2 A par bobine** selon le modèle.

---

## 1. Principe du microstepping

Un driver pas-à-pas découpe chaque pas mécanique du moteur en **micro-pas** en modulant le courant dans les deux bobines. Plus la résolution est élevée :

- mouvement plus fluide, moins de vibrations / bruit
- couple par micro-pas plus faible
- il faut **plus d'impulsions STEP** pour faire un tour (résolution × 200 pas/tour pour un NEMA17 standard)

Les broches **MS1, MS2, MS3** (parfois MS1/MS2 seules, ou CFG1/CFG2 sur TMC) sélectionnent ce facteur de division. Sur la plupart des modules elles sont tirées à GND par des résistances pull-down internes : laissées flottantes → niveau bas → mode pas entier.

---

## 2. Broches de contrôle communes : ENABLE, RESET, SLEEP, FAULT

Ces broches existent (avec quelques nuances) sur **tous** les drivers StepStick (A4988, DRV8825, TMC21xx). Leur compréhension évite 90 % des problèmes "le moteur ne tourne pas".

### ENABLE (`EN` / `ENN`)

- **Active bas** sur A4988, DRV8825, TMC2208, TMC2209, TMC2130 → tirer à **GND** pour activer le driver.
- Au reset de l'Arduino (broches en INPUT haute impédance), un **pull-up** interne (présent sur la plupart des modules) garde le driver **désactivé** par défaut → le moteur n'est pas en couple, on peut le tourner à la main.
- Quand ENABLE = HIGH, le driver coupe le courant des bobines : économie d'énergie, pas de chauffe, **mais le moteur perd sa position de maintien** (pas de couple).
- Sur les TMC en mode UART/SPI, on peut aussi désactiver via registre (`TOFF=0`).

### RESET (A4988 / DRV8825 uniquement)

- **Active bas**. Quand tirée à GND, réinitialise la logique interne (translator) à la position "home" du cycle de micro-pas.
- **Doit impérativement être à HIGH** pour que le driver fonctionne. Pas de pull-up interne sur la plupart des breakouts → si on la laisse flottante, le driver reste bloqué en reset.
- Astuce courante : **relier RESET à SLEEP** sur le PCB (ou par un jumper) pour les sortir du reset en même temps qu'on active le driver. C'est ce que font la plupart des shields CNC v3.
- TMC2208/2209/2130 n'ont **pas** de broche RESET dédiée (le reset se fait via la coupure VDD ou via UART/SPI).

### SLEEP (`SLP` / `nSLEEP`)

- **Active bas**. À LOW → mode basse consommation (charge pump éteinte, sorties désactivées).
- Doit être à HIGH pour le fonctionnement normal.
- Le réveil prend ~1 ms (le temps que la charge pump remonte) → ne pas envoyer de STEP juste après.
- Sur TMC2208/2209/2130, pas de broche SLEEP (gestion via `freewheel` / `pwr_down` en registre).

### FAULT (DRV8825) / DIAG (TMC22xx) / DIAG1 (TMC2130)

- **Sortie** du driver, à lire en INPUT côté Arduino.
- DRV8825 : `nFAULT` passe à LOW en cas de surchauffe ou surintensité. À monitorer sur une interruption.
- TMC2209/TMC2130 : DIAG signale les conditions configurables (StallGuard, surchauffe, pré-warning) → utile pour le **homing sensorless**.

### Tableau récapitulatif des niveaux logiques au repos

| Broche  | A4988 | DRV8825 | TMC2130 | TMC2208 | TMC2209 | État pour fonctionner |
|---------|-------|---------|---------|---------|---------|-----------------------|
| ENABLE  | ✅    | ✅      | ✅      | ✅      | ✅      | LOW (active bas)      |
| RESET   | ✅    | ✅      | —       | —       | —       | HIGH (sinon bloqué)   |
| SLEEP   | ✅    | ✅      | —       | —       | —       | HIGH                  |
| FAULT   | —     | ✅ (out)| —       | —       | —       | lecture (LOW = défaut)|
| DIAG    | —     | —       | ✅      | —       | ✅      | lecture (config UART) |

---

## 3. A4988 (Allegro)

3 broches de configuration : **MS1, MS2, MS3**.

### Microstepping

| MS1 | MS2 | MS3 | Résolution     | Pas/tour (NEMA17 1.8°) |
|-----|-----|-----|----------------|------------------------|
| L   | L   | L   | Pas entier     | 200                    |
| H   | L   | L   | 1/2 pas        | 400                    |
| L   | H   | L   | 1/4 pas        | 800                    |
| H   | H   | L   | 1/8 pas        | 1600                   |
| H   | H   | H   | 1/16 pas       | 3200                   |

### Brochage StepStick / Pololu (vue de dessus)

```
        ┌──────────────────┐
   EN ──┤ 1             16 ├── VMOT
   MS1 ─┤ 2             15 ├── GND   (puissance)
   MS2 ─┤ 3             14 ├── 2B  ─┐ bobine B
   MS3 ─┤ 4             13 ├── 2A  ─┘
   RST ─┤ 5             12 ├── 1A  ─┐ bobine A
   SLP ─┤ 6             11 ├── 1B  ─┘
  STEP ─┤ 7             10 ├── VDD  (3.3–5.5 V logique)
   DIR ─┤ 8              9 ├── GND  (logique)
        └──────────────────┘
```

### Caractéristiques électriques

| Paramètre              | Valeur                       |
|------------------------|------------------------------|
| Tension logique VDD    | **3.0 – 5.5 V**              |
| Tension moteur VMOT    | **8 – 35 V**                 |
| Courant max / bobine   | **2 A** (avec dissipateur + ventilation), 1 A continu sans |
| Courant repos typique  | ~10 mA                       |
| Microstep max          | 1/16                         |
| Fréquence STEP max     | ~250 kHz                     |
| Protection thermique   | Oui (TSD ~165 °C)            |
| Protection court-circuit | Limitée                    |

### Réglage du courant (Vref)

- Formule : `Vref = Imax × 8 × Rs`
- Rs (résistances de shunt) typique sur Pololu : **0.05 Ω** ou **0.1 Ω** → vérifier sur le PCB (sérigraphie R050 ou R100).
- Pour Rs = 0.1 Ω : `Vref ≈ 0.8 × Imax` (donc Vref = 0.8 V → 1 A).
- Mesurer Vref entre la vis du potentiomètre et GND, **driver sous tension logique mais sans VMOT**.

---

## 4. DRV8825 (Texas Instruments)

3 broches : **MODE0, MODE1, MODE2** (souvent encore sérigraphiées MS1/MS2/MS3 sur les breakouts, **mais leur table diffère** de l'A4988 — attention aux drop-in replacements).

### Microstepping

| MODE0 (MS1) | MODE1 (MS2) | MODE2 (MS3) | Résolution  | Pas/tour |
|-------------|-------------|-------------|-------------|----------|
| L           | L           | L           | Pas entier  | 200      |
| H           | L           | L           | 1/2 pas     | 400      |
| L           | H           | L           | 1/4 pas     | 800      |
| H           | H           | L           | 1/8 pas     | 1600     |
| L           | L           | H           | 1/16 pas    | 3200     |
| H           | L           | H           | 1/32 pas    | 6400     |
| L           | H           | H           | 1/32 pas    | 6400     |
| H           | H           | H           | 1/32 pas    | 6400     |

### Brochage StepStick (vue de dessus, **pin-compatible A4988**)

```
        ┌──────────────────┐
   EN ──┤ 1             16 ├── VMOT
   MS1 ─┤ 2             15 ├── GND   (puissance)
   MS2 ─┤ 3             14 ├── B2  ─┐ bobine B
   MS3 ─┤ 4             13 ├── B1  ─┘
   RST ─┤ 5             12 ├── A1  ─┐ bobine A
   SLP ─┤ 6             11 ├── A2  ─┘
  STEP ─┤ 7             10 ├── FAULT (open-drain, pull-up à VDD requis)
   DIR ─┤ 8              9 ├── GND  (logique)
        └──────────────────┘
```

> Le DRV8825 n'a pas de VDD séparé : la logique est alimentée en interne, **mais nFAULT (pin 10) sort à la place du VDD**. Mettre un pull-up 10 kΩ vers 5 V si on lit FAULT.

### Caractéristiques électriques

| Paramètre              | Valeur                       |
|------------------------|------------------------------|
| Tension logique        | **2.5 – 5.25 V**             |
| Tension moteur VMOT    | **8.2 – 45 V**               |
| Courant max / bobine   | **2.5 A** (avec dissipateur + ventilation), 1.5 A continu sans |
| Microstep max          | 1/32                         |
| Fréquence STEP max     | ~250 kHz                     |
| Décroissance courant   | Mixed / Slow / Fast (auto)   |
| Protection             | OCP, TSD, UVLO, FAULT pin    |

### Réglage du courant (Vref)

- Formule : `Vref = Imax / 2` (Rs = 0.1 Ω, Pololu/StepStick standard).
- Pour 1 A → Vref = **0.5 V**. Pour 1.5 A → Vref = **0.75 V**.
- ⚠️ **Refaire le réglage Vref si on remplace un A4988 par un DRV8825** : la formule est différente, sinon le moteur surchauffe ou perd des pas.

---

## 5. TMC2130 (Trinamic)

Driver "haut de gamme" plus ancien que les 22xx, qui utilise **SPI** (pas UART) pour la configuration. Brochage similaire au format StepStick mais avec broches additionnelles (CS, SDI, SDO, SCK, DIAG0, DIAG1).

### Microstepping (pins CFG, mode standalone)

En mode standalone (sans SPI), les broches **CFG1, CFG2, CFG3** définissent la résolution. Sur les modules StepStick TMC2130 elles sont parfois sérigraphiées MS1/MS2/MS3 :

| CFG1 | CFG2 | Résolution STEP | Pas/tour |
|------|------|-----------------|----------|
| GND  | GND  | 1/2 pas         | 400      |
| VCC  | GND  | 1/4 pas         | 800      |
| GND  | VCC  | 1/16 pas        | 3200     |
| VCC  | VCC  | 1/4 pas + interp 256 | 800 (lissé) |

> En mode SPI (recommandé) ces broches sont ignorées et on configure tout par registre :
> ```cpp
> driver.microsteps(16);   // 1, 2, 4, 8, 16, 32, 64, 128, 256
> ```

### Brochage StepStick TMC2130 SPI (vue de dessus)

```
        ┌──────────────────┐
   EN ──┤ 1             16 ├── VMOT
   MS1/CFG1 ─┤ 2         15 ├── GND   (puissance)
   MS2/CFG2 ─┤ 3         14 ├── M2B  ─┐ bobine B
   MS3/CFG3 ─┤ 4         13 ├── M2A  ─┘
   SDO  ─┤ 5             12 ├── M1A  ─┐ bobine A
   SCK  ─┤ 6             11 ├── M1B  ─┘
  STEP ─┤ 7             10 ├── VIO  (3.3–5 V logique)
   DIR ─┤ 8              9 ├── GND  (logique)
        └──────────────────┘
       + broches latérales : CS (SPI chip select),
         SDI (MOSI), DIAG0, DIAG1
```

> ⚠️ Le brochage exact varie selon les fabricants (Watterott SilentStepStick TMC2130 vs FYSETC vs BIGTREETECH). Sur certaines versions, MS1/MS2/MS3 partagent les broches avec SDO/SCK/CS. **Toujours vérifier le PCB**.

### Caractéristiques électriques

| Paramètre              | Valeur                       |
|------------------------|------------------------------|
| Tension logique VIO    | **3.3 – 5 V**                |
| Tension moteur VMOT    | **5.5 – 46 V**               |
| Courant max / bobine   | **1.2 A RMS** continu (1.7 A pic), avec dissipateur |
| Microstep matériel     | jusqu'à **1/256**            |
| Interface              | SPI (4 fils) ou Step/Dir + CFG |
| Modes silencieux       | StealthChop, SpreadCycle     |
| Diagnostic             | DIAG0, DIAG1 (StallGuard2)   |
| Protection             | OCP, TSD, UVLO, court-circuit |

### Réglage du courant

- Par **potentiomètre** (Vref) en mode standalone : `Irms ≈ Vref × 0.71` (formule typique Watterott Rs=0.11 Ω). Pour 1 A RMS → Vref ≈ 1.4 V.
- Par **SPI** (recommandé) avec la lib TMCStepper :
  ```cpp
  driver.rms_current(800);  // 800 mA RMS
  driver.microsteps(16);
  driver.en_pwm_mode(true); // StealthChop
  ```
- ⚠️ Le TMC2130 chauffe vite à plein régime. Au-delà de 1 A RMS prévoir refroidissement actif.

### Avantages vs TMC22xx

- Plus de registres avancés (chopper, coolStep, dcStep).
- StallGuard2 (équivalent de StallGuard sur 2209).
- SPI plus rapide et fiable que l'UART pour des reconfigurations fréquentes.
- **Inconvénients** : SPI utilise plus de broches MCU (4 vs 1 pour UART), driver plus cher, et les modules sont moins courants aujourd'hui (le TMC2209 l'a largement remplacé).

---

## 6. TMC2208 / TMC2209 (Trinamic / Watterott / BIGTREETECH)

Architecture similaire au 2130 mais interface **UART** (1 fil) au lieu de SPI. Pilotage **sinusoïdal interne 1/256 de pas**, mode **StealthChop** silencieux.

### TMC2208 — broches MS1 / MS2

Seulement **2 broches** (pas de MS3). Les modules type StepStick BIGTREETECH ont aussi un cavalier UART.

| MS1 | MS2 | Résolution STEP | Pas/tour |
|-----|-----|-----------------|----------|
| L   | L   | 1/8 pas         | 1600     |
| H   | L   | 1/2 pas         | 400      |
| L   | H   | 1/4 pas         | 800      |
| H   | H   | 1/16 pas        | 3200     |

> En interne le moteur tourne toujours en 1/256 (interpolation `intpol=1` par défaut), mais le nombre d'impulsions STEP requises depuis l'Arduino dépend de cette table.

### TMC2209 — broches MS1 / MS2

Idem 2 broches, **table différente** :

| MS1 | MS2 | Résolution STEP | Pas/tour |
|-----|-----|-----------------|----------|
| L   | L   | 1/8 pas         | 1600     |
| H   | L   | 1/32 pas        | 6400     |
| L   | H   | 1/64 pas        | 12800    |
| H   | H   | 1/16 pas        | 3200     |

> **Attention** : la table TMC2209 n'est pas la même que celle du TMC2208. Vérifier la datasheet exacte de la révision du module (Watterott, Fysetc, BIGTREETECH peuvent câbler différemment).

### Brochage StepStick TMC2208/2209 (vue de dessus)

```
        ┌──────────────────┐
   EN ──┤ 1             16 ├── VMOT
   MS1 ─┤ 2             15 ├── GND   (puissance)
   MS2 ─┤ 3             14 ├── M2B  ─┐ bobine B
  PDN/UART ─┤ 4         13 ├── M2A  ─┘
  (2208) ou
   SPRD ─┤ 4   (2209)
  DIAG ──┤ 5             12 ├── M1A  ─┐ bobine A
  INDEX ─┤ 6             11 ├── M1B  ─┘
  STEP ──┤ 7             10 ├── VIO  (3.3–5 V logique)
   DIR ──┤ 8              9 ├── GND  (logique)
        └──────────────────┘
```

> Sur TMC2209, la broche 4 est **SPREAD** (sélection mode chopper). Sur TMC2208 c'est **PDN_UART** qui sert aussi de TX/RX UART.
> La broche **DIAG** sort un signal d'erreur ou de StallGuard (2209).

### Mode UART

Sur TMC2208/2209, MS1/MS2 servent aussi à fixer l'**adresse UART** (TMC2209). En mode UART (via la lib TMCStepper), on **ignore les broches MS** et on configure la résolution par registre :

```cpp
driver.begin();
driver.toff(5);
driver.rms_current(800);    // mA
driver.microsteps(16);
driver.en_spreadCycle(false); // StealthChop ON
```

### Caractéristiques électriques

| Paramètre              | TMC2208           | TMC2209           |
|------------------------|-------------------|-------------------|
| Tension logique VIO    | 3.3 – 5 V         | 3.3 – 5 V         |
| Tension moteur VMOT    | **5.5 – 36 V**    | **4.75 – 29 V**   |
| Courant max / bobine   | 1.2 A RMS / 2 A pic | **1.7 A RMS** / 2.8 A pic (mieux dissipé) |
| Microstep matériel     | 1/256 (interp.)   | 1/256 (interp.)   |
| Interface config       | UART 1 fil        | UART 1 fil + adresse |
| Modes silencieux       | StealthChop2      | StealthChop2      |
| Diagnostic             | DIAG (basique)    | DIAG + **StallGuard4** |

---

## 7. Tableau récapitulatif rapide

| Driver   | MS pins | µstep max | VMOT       | I max bobine    | Logique  | Réglage I              | Interface config | Notes                         |
|----------|---------|-----------|------------|-----------------|----------|------------------------|------------------|-------------------------------|
| A4988    | 3       | 1/16      | 8–35 V     | 2 A pic         | 3–5.5 V  | Vref ≈ 0.8 × Imax      | Pins (MS1/2/3)   | Standard, bruyant, pas cher   |
| DRV8825  | 3       | 1/32      | 8.2–45 V   | 2.5 A pic       | 2.5–5.25 V | Vref ≈ Imax / 2      | Pins (MODE0/1/2) | Drop-in A4988 mais **table différente** + Vref différent |
| TMC2130  | 3 (CFG) | 1/256     | 5.5–46 V   | 1.2 A RMS       | 3.3–5 V  | Vref ou SPI            | **SPI**          | Silencieux, StallGuard2       |
| TMC2208  | 2       | 1/256     | 5.5–36 V   | 1.2 A RMS       | 3.3–5 V  | Vref ou UART           | UART 1 fil       | Silencieux, sans homing sensorless |
| TMC2209  | 2       | 1/256     | 4.75–29 V  | **1.7 A RMS**   | 3.3–5 V  | Vref ou UART           | UART 1 fil + addr| Silencieux + StallGuard4 (homing) |

---

## 8. Câblage type Arduino UNO

Identique pour les drivers Step/Dir classiques (à part les broches MS) :

```
Arduino                Driver
-------                ------
D2  ───────── STEP
D3  ───────── DIR
D4  ───────── ENABLE  (LOW = activé)
D5  ───────── MS1 / CFG1
D6  ───────── MS2 / CFG2
D7  ───────── MS3 / CFG3      (A4988, DRV8825, TMC2130 standalone)
D8  ───────── RESET           (A4988 / DRV8825)  ─┐ ou jumper RST↔SLP
D9  ───────── SLEEP           (A4988 / DRV8825)  ─┘ et tirer à HIGH
5V  ───────── VDD / VIO
GND ───────── GND (logique)

Alim moteur  ───────── VMOT  (12–24 V typiquement pour NEMA17)
                       GND   (commune avec GND Arduino)
Condo 100 µF entre VMOT et GND (impératif !)
Bobines A1/A2 et B1/B2 ───── moteur
```

### Câblage SPI pour TMC2130

```
Arduino UNO            TMC2130
-----------            -------
D10 ────────── CS       (chip select)
D11 ────────── SDI      (MOSI)
D12 ────────── SDO      (MISO)
D13 ────────── SCK
D2  ────────── STEP
D3  ────────── DIR
D4  ────────── EN       (LOW = actif)
D9  ────────── DIAG1    (optionnel, StallGuard)
3.3V ───────── VIO
GND ────────── GND
```

### Câblage UART pour TMC2208/2209

```
Arduino UNO            TMC2209
-----------            -------
D2  ────────── STEP
D3  ────────── DIR
D4  ────────── EN
D7  ────────── PDN_UART (via résistance 1 kΩ — RX et TX se partagent ce fil)
                         + relier RX et TX de l'Arduino via 1 kΩ chacun
D9  ────────── DIAG     (optionnel, StallGuard)
5V  ────────── VIO
GND ────────── GND
```

> ⚠️ **Toujours mettre le condensateur électrolytique 100 µF** entre VMOT et GND, au plus près du driver. Sans lui, les pics de tension détruisent le pont en H.
> ⚠️ **Ne jamais déconnecter le moteur driver sous tension** : ça crée une FEM qui claque l'étage de sortie.
> ⚠️ **Sur A4988/DRV8825**, ne pas oublier de tirer **RESET** et **SLEEP** à HIGH (ou les jumper ensemble), sinon le driver reste muet sans erreur visible.

---

## 9. Exemple Arduino minimal (compatible A4988 / DRV8825)

```cpp
const uint8_t STEP_PIN   = 2;
const uint8_t DIR_PIN    = 3;
const uint8_t ENABLE_PIN = 4;
const uint8_t MS1_PIN    = 5;
const uint8_t MS2_PIN    = 6;
const uint8_t MS3_PIN    = 7;
const uint8_t RESET_PIN  = 8;
const uint8_t SLEEP_PIN  = 9;

void setMicrostepA4988(uint8_t denom) {
  // denom ∈ {1, 2, 4, 8, 16}
  switch (denom) {
    case 1:  digitalWrite(MS1_PIN, LOW);  digitalWrite(MS2_PIN, LOW);  digitalWrite(MS3_PIN, LOW);  break;
    case 2:  digitalWrite(MS1_PIN, HIGH); digitalWrite(MS2_PIN, LOW);  digitalWrite(MS3_PIN, LOW);  break;
    case 4:  digitalWrite(MS1_PIN, LOW);  digitalWrite(MS2_PIN, HIGH); digitalWrite(MS3_PIN, LOW);  break;
    case 8:  digitalWrite(MS1_PIN, HIGH); digitalWrite(MS2_PIN, HIGH); digitalWrite(MS3_PIN, LOW);  break;
    case 16: digitalWrite(MS1_PIN, HIGH); digitalWrite(MS2_PIN, HIGH); digitalWrite(MS3_PIN, HIGH); break;
  }
}

void setup() {
  pinMode(STEP_PIN,   OUTPUT);
  pinMode(DIR_PIN,    OUTPUT);
  pinMode(ENABLE_PIN, OUTPUT);
  pinMode(MS1_PIN,    OUTPUT);
  pinMode(MS2_PIN,    OUTPUT);
  pinMode(MS3_PIN,    OUTPUT);
  pinMode(RESET_PIN,  OUTPUT);
  pinMode(SLEEP_PIN,  OUTPUT);

  digitalWrite(RESET_PIN,  HIGH);  // sortir du reset
  digitalWrite(SLEEP_PIN,  HIGH);  // sortir du sleep
  digitalWrite(ENABLE_PIN, LOW);   // active le driver
  digitalWrite(DIR_PIN,    HIGH);  // sens
  setMicrostepA4988(16);           // 1/16 → 3200 pas/tour
}

void loop() {
  digitalWrite(STEP_PIN, HIGH);
  delayMicroseconds(500);
  digitalWrite(STEP_PIN, LOW);
  delayMicroseconds(500);
}
```

### Exemple TMC2130 en SPI (lib TMCStepper)

```cpp
#include <TMCStepper.h>

#define EN_PIN    4
#define STEP_PIN  2
#define DIR_PIN   3
#define CS_PIN    10
#define R_SENSE   0.11f   // Watterott SilentStepStick TMC2130

TMC2130Stepper driver(CS_PIN, R_SENSE);

void setup() {
  pinMode(EN_PIN, OUTPUT);
  digitalWrite(EN_PIN, LOW);

  SPI.begin();
  driver.begin();
  driver.toff(5);
  driver.rms_current(800);   // 800 mA RMS
  driver.microsteps(16);
  driver.en_pwm_mode(true);  // StealthChop
}
```

Pour un projet réel, utiliser **AccelStepper** (rampes accel/décel) ou **TMCStepper** (config SPI/UART pour les TMC).

---

## 10. Choisir un driver pour le slit-scanner

- **A4988** : OK pour prototyper, mais bruyant et limité à 1/16. À éviter si l'audio compte ou si on veut un mouvement très lent et fluide (le micro-pas grossier crée des "à-coups" visibles à la caméra à basse vitesse).
- **DRV8825** : meilleure résolution (1/32) et plus de tension dispo, mais toujours bruyant. Bon compromis si on a besoin de couple à plus haute tension.
- **TMC2130** : silencieux, 1/256 interp., contrôle SPI très fin, StallGuard2. Excellent pour un slit-scan exigeant — mais utilise 4 broches SPI.
- **TMC2208** : silencieux, mouvement très lisse, UART 1 fil → idéal pour un slit-scan où la vitesse linéaire de la fente doit être ultra-régulière.
- **TMC2209** : recommandé si on n'a qu'un driver à choisir. Même qualité de mouvement que le 2208, plus de courant (1.7 A RMS) + **StallGuard4** pour faire un homing sans switch mécanique en début/fin de course.

Pour un slit-scanner, viser une résolution effective élevée (≥ 1/16) afin d'éviter les marches visibles dans l'image quand la vitesse est basse.
