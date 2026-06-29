"""
Collecte et visualisation des trains passant sur la voie ferrée de Saint-Nolff.

Saint-Nolff n'a pas de gare, mais est situé sur la ligne Quimper↔Rennes/Nantes,
entre Vannes (à l'ouest) et Questembert/Redon (à l'est).

Détection : un train passe par Saint-Nolff s'il comporte au moins un arrêt
à l'ouest ET au moins un arrêt à l'est dans le tableau kilométrique du corridor.
Cela capture les trains directs qui sautent Questembert (ex. TGV Vannes→Redon).

Estimation du temps de passage : interpolation linéaire kilométrique entre les deux
arrêts réels les plus proches de chaque côté de Saint-Nolff dans le VJ.

Gares interrogées : Vannes, Questembert, Lorient, Redon, Rennes.

Météo : Open-Meteo (gratuit, sans clé API), données horaires agrégées par demi-journée.
"""

import json
import os
import sys
import time
from datetime import datetime, timedelta
from pathlib import Path

import matplotlib.patches as mpatches
import matplotlib.pyplot as plt
import numpy as np
import requests
from dotenv import load_dotenv

# ---------------------------------------------------------------------------
# Configuration
# ---------------------------------------------------------------------------

BASE_URL = "https://api.sncf.com/v1/coverage/sncf"
WEATHER_URL = "https://api.open-meteo.com/v1/forecast"

# Coordonnées de Saint-Nolff
SAINT_NOLFF_LAT = 47.69
SAINT_NOLFF_LON = -2.62

# ---------------------------------------------------------------------------
# Tableau kilométrique du corridor (distance cumulée depuis Quimper, en km)
# Saint-Nolff se situe à km 106, entre Vannes (97) et Questembert (120).
# Les deux branches après Redon (→ Rennes et → Nantes) sont codées à > 145
# pour qu'elles soient reconnues comme "est de Saint-Nolff".
# ---------------------------------------------------------------------------
SAINT_NOLFF_KM = 106

# Clé = fragment de nom de gare en minuscules (correspondance partielle)
# Valeur = position kilométrique sur le corridor
STATION_KM: dict[str, int] = {
    # ── Ouest de Saint-Nolff ────────────────────────────────────────────
    "quimper":        0,
    "rosporden":     14,
    "bannalec":      21,
    "quimperlé":     32,
    "gestel":        38,
    "lorient":       52,
    "hennebont":     58,
    "brandérion":    64,
    "landévant":     69,
    "landaul":       74,   # Landaul - Mendon
    "auray":         80,
    "sainte-anne":   85,   # Sainte-Anne-d'Auray
    "vannes":        97,
    # ── Est de Saint-Nolff ──────────────────────────────────────────────
    "questembert":  120,
    "malansac":     131,
    "redon":        145,
    # Branche → Rennes (via Messac)
    "beslé":        155,
    "fougeray":     163,
    "messac":       175,
    "bruz":         189,
    "rennes":       199,
    # Branche → Nantes (via Savenay)
    "sévérac":      152,
    "saint-gildas": 158,
    "drefféac":     164,
    "pontchâteau":  169,
    "savenay":      176,
    "saint-étienne-de-montluc": 188,
    "nantes":       206,
}

# Gares à interroger pour capturer tous les VJ du corridor
ANCHOR_STATIONS: dict[str, str] = {
    "Lorient":     "stop_area:SNCF:87476002",  # ouest lointain
    "Vannes":      "stop_area:SNCF:87476606",  # ouest principal
    "Questembert": "stop_area:SNCF:87476671",  # est proche
    "Redon":       "stop_area:SNCF:87471300",  # est (capte les trains sans arrêt à Questembert)
    "Rennes":      "stop_area:SNCF:87471003",  # est lointain
}

CACHE_DIR = Path("cache")
CACHE_DIR.mkdir(exist_ok=True)

# Demi-journées : (label, heure_debut_incluse, heure_fin_exclue, couleur)
PERIODS = [
    ("Nuit",       0,   6,  "#1a1a6e"),
    ("Matin",      6,  12,  "#f4a836"),
    ("Après-midi", 12, 18,  "#4fc3f7"),
    ("Soir",       18, 24,  "#7e57c2"),
]

DAYS_FR = ["Lundi", "Mardi", "Mercredi", "Jeudi", "Vendredi", "Samedi", "Dimanche"]

# Codes météo WMO → (description courte, emoji terminal, symbole matplotlib BMP)
# Les emojis (plan > U+FFFF) ne sont pas rendus par DejaVu Sans dans matplotlib ;
# on utilise donc des symboles Unicode du plan de base pour la visualisation.
WMO_CODES: dict[int, tuple[str, str, str]] = {
    0:  ("Dégagé",        "☀",  "☀"),   # U+2600 — dans DejaVu
    1:  ("Peu nuageux",   "🌤", "☀~"),
    2:  ("Nuageux",       "⛅", "~☁"),
    3:  ("Couvert",       "☁",  "☁"),   # U+2601 — dans DejaVu
    45: ("Brouillard",    "🌫", "≋"),    # U+224B
    48: ("Brouillard",    "🌫", "≋"),
    51: ("Bruine",        "🌦", "☔"),   # U+2614 — dans DejaVu
    53: ("Bruine mod.",   "🌦", "☔"),
    55: ("Bruine dense",  "🌧", "☔+"),
    61: ("Pluie légère",  "🌧", "☔"),
    63: ("Pluie mod.",    "🌧", "☔☔"),
    65: ("Pluie forte",   "🌧", "☔☔+"),
    71: ("Neige légère",  "❄",  "❄"),   # U+2744 — dans DejaVu
    73: ("Neige mod.",    "❄",  "❄❄"),
    75: ("Neige forte",   "❄",  "❄❄+"),
    77: ("Grains neige",  "❄",  "❄~"),
    80: ("Averses",       "🌦", "☔~"),
    81: ("Averses mod.",  "🌧", "☔☔"),
    82: ("Averses fort.", "⛈", "⚡☔"),  # U+26A1 — dans DejaVu
    85: ("Averses neige", "❄",  "❄☔"),
    86: ("Averses neige", "❄",  "❄☔+"),
    95: ("Orage",         "⛈", "⚡"),
    96: ("Orage+grêle",   "⛈", "⚡*"),
    99: ("Orage+grêle",   "⛈", "⚡*+"),
}


# ---------------------------------------------------------------------------
# API helpers — SNCF
# ---------------------------------------------------------------------------

def api_get(path: str, api_key: str, params: dict | None = None, retries: int = 3) -> dict:
    url = f"{BASE_URL}/{path}"
    for attempt in range(retries):
        try:
            r = requests.get(url, auth=(api_key, ""), params=params, timeout=30)
            if r.status_code == 429:
                wait = 10 * (attempt + 1)
                print(f"  Rate limit, attente {wait}s…", flush=True)
                time.sleep(wait)
                continue
            r.raise_for_status()
            return r.json()
        except requests.RequestException as e:
            if attempt == retries - 1:
                print(f"  Erreur API ({url}): {e}")
                return {}
            time.sleep(2)
    return {}


def cached_get(cache_key: str, path: str, api_key: str, params: dict | None = None) -> dict:
    cache_file = CACHE_DIR / f"{cache_key}.json"
    if cache_file.exists():
        return json.loads(cache_file.read_text())
    data = api_get(path, api_key, params)
    if data:
        cache_file.write_text(json.dumps(data))
    return data


# ---------------------------------------------------------------------------
# Météo — Open-Meteo
# ---------------------------------------------------------------------------

def collect_weather(start_date: datetime, end_date: datetime) -> dict[str, dict[str, dict]]:
    """
    Retourne la météo par demi-journée pour chaque jour de la semaine.
    Structure : { "2026-04-06": { "Matin": {"temp": 12.3, "precip": 0.0, "wmo": 1, ...}, ... } }
    """
    cache_key = f"meteo_{start_date.strftime('%Y%m%d')}_{end_date.strftime('%Y%m%d')}"
    cache_file = CACHE_DIR / f"{cache_key}.json"

    if cache_file.exists():
        return json.loads(cache_file.read_text())

    print("Collecte météo Open-Meteo…", flush=True)
    params = {
        "latitude": SAINT_NOLFF_LAT,
        "longitude": SAINT_NOLFF_LON,
        "hourly": "temperature_2m,precipitation,weathercode,windspeed_10m",
        "timezone": "Europe/Paris",
        "start_date": start_date.strftime("%Y-%m-%d"),
        "end_date": end_date.strftime("%Y-%m-%d"),
    }
    try:
        r = requests.get(WEATHER_URL, params=params, timeout=30)
        r.raise_for_status()
        raw = r.json()
    except requests.RequestException as e:
        print(f"  Erreur météo : {e}")
        return {}

    hourly = raw.get("hourly", {})
    times = hourly.get("time", [])
    temps = hourly.get("temperature_2m", [])
    precips = hourly.get("precipitation", [])
    wmocodes = hourly.get("weathercode", [])
    winds = hourly.get("windspeed_10m", [])

    # Agrégation par demi-journée
    result: dict[str, dict[str, dict]] = {}
    for i, t_str in enumerate(times):
        dt = datetime.fromisoformat(t_str)
        date_str = dt.date().isoformat()
        hour = dt.hour
        period_label = next(
            (label for label, h0, h1, _ in PERIODS if h0 <= hour < h1),
            "Nuit"
        )
        result.setdefault(date_str, {p[0]: {"temps": [], "precips": [], "wmocodes": [], "winds": []} for p in PERIODS})
        result[date_str][period_label]["temps"].append(temps[i] if i < len(temps) else None)
        result[date_str][period_label]["precips"].append(precips[i] if i < len(precips) else None)
        result[date_str][period_label]["wmocodes"].append(wmocodes[i] if i < len(wmocodes) else None)
        result[date_str][period_label]["winds"].append(winds[i] if i < len(winds) else None)

    # Calcul des agrégats
    aggregated: dict[str, dict[str, dict]] = {}
    for date_str, periods in result.items():
        aggregated[date_str] = {}
        for period_label, vals in periods.items():
            valid_temps = [v for v in vals["temps"] if v is not None]
            valid_precips = [v for v in vals["precips"] if v is not None]
            valid_wmocodes = [v for v in vals["wmocodes"] if v is not None]
            valid_winds = [v for v in vals["winds"] if v is not None]
            # Code WMO dominant = le plus sévère (max)
            dominant_wmo = max(valid_wmocodes) if valid_wmocodes else 0
            aggregated[date_str][period_label] = {
                "temp_avg": round(sum(valid_temps) / len(valid_temps), 1) if valid_temps else None,
                "temp_min": round(min(valid_temps), 1) if valid_temps else None,
                "temp_max": round(max(valid_temps), 1) if valid_temps else None,
                "precip_total": round(sum(valid_precips), 1) if valid_precips else None,
                "wind_avg": round(sum(valid_winds) / len(valid_winds), 1) if valid_winds else None,
                "wmo_code": dominant_wmo,
                "wmo_desc": WMO_CODES.get(dominant_wmo, ("Inconnu", "?", "?"))[0],
                "wmo_icon": WMO_CODES.get(dominant_wmo, ("Inconnu", "?", "?"))[1],
                "wmo_icon_safe": WMO_CODES.get(dominant_wmo, ("Inconnu", "?", "?"))[2],
            }

    cache_file.write_text(json.dumps(aggregated))
    return aggregated


# ---------------------------------------------------------------------------
# Parsing helpers
# ---------------------------------------------------------------------------

def hhmmss_to_minutes(t: str) -> int:
    """Convertit 'HHMMSS' ou 'HH:MM:SS' en minutes depuis minuit."""
    t = t.replace(":", "")
    h, m = int(t[:2]), int(t[2:4])
    return h * 60 + m


def get_period(minutes: int) -> tuple[str, str]:
    """Retourne le label et la couleur de la demi-journée pour un temps en minutes."""
    hour = (minutes % 1440) // 60
    for label, h_start, h_end, color in PERIODS:
        if h_start <= hour < h_end:
            return label, color
    return "Nuit", PERIODS[0][3]


def parse_train_type(physical_mode: str, vj_id: str) -> str:
    """Normalise le type de train depuis physical_mode et le code rt_piv."""
    pm = physical_mode.lower()
    if "ter" in pm or "intercit" in pm:
        return "TER"
    if "tgv" in pm or "inouï" in pm or "inoui" in pm:
        return "TGV"
    if "autocar" in pm or "coach" in pm.lower():
        return "Car"
    if "transilien" in pm:
        return "Transilien"
    # Fallback sur le code rt_piv dans le vj_id
    vj_lower = vj_id.lower()
    if "longdistance" in vj_lower:
        return "TGV"
    if "regionrail" in vj_lower or "regionalrail" in vj_lower:
        return "TER"
    if "coach" in vj_lower:
        return "Car"
    return physical_mode or "?"


# ---------------------------------------------------------------------------
# Collecte des trains
# ---------------------------------------------------------------------------

def get_vehicle_journey_stops(vj_id: str, api_key: str) -> list[dict]:
    """Retourne la liste des stop_times d'un vehicle_journey."""
    safe_id = vj_id.replace(":", "_").replace("/", "_")
    data = cached_get(f"vj_{safe_id}", f"vehicle_journeys/{vj_id}", api_key)
    vjs = data.get("vehicle_journeys", [])
    if not vjs:
        return []
    return vjs[0].get("stop_times", [])


def get_station_km(stop_name: str) -> int | None:
    """Retourne la position km du corridor pour un nom de gare, ou None si inconnue."""
    name = stop_name.lower()
    for key, km in STATION_KM.items():
        if key in name:
            return km
    return None


def estimate_saint_nolff(stop_times: list[dict]) -> tuple[int, str] | None:
    """
    Détermine si un train passe par Saint-Nolff et estime l'heure de passage.

    Retourne (minutes_depuis_minuit, sens) ou None si le train ne passe pas.
    sens = "est" (Vannes→Redon/Rennes) ou "ouest" (Redon/Rennes→Vannes).

    Algorithme :
      1. Classer chaque arrêt selon sa position km sur le corridor.
      2. Vérifier qu'il y a des arrêts des deux côtés de Saint-Nolff (km 106).
      3. Déterminer le sens (l'arrêt ouest précède-t-il l'arrêt est dans le VJ ?).
      4. Interpoler le temps entre l'arrêt adjacent à l'ouest et celui à l'est.
    """
    # (journey_index, km, stop_time_dict)
    west: list[tuple[int, int, dict]] = []
    east: list[tuple[int, int, dict]] = []

    for j_idx, st in enumerate(stop_times):
        name = st.get("stop_point", {}).get("name", "")
        km = get_station_km(name)
        if km is None:
            continue
        if km < SAINT_NOLFF_KM:
            west.append((j_idx, km, st))
        elif km > SAINT_NOLFF_KM:
            east.append((j_idx, km, st))

    if not west or not east:
        return None  # Le train ne traverse pas le corridor

    # Sens du train : si le premier arrêt ouest (dans le VJ) précède le premier est → vers l'est
    first_west_jidx = min(w[0] for w in west)
    first_east_jidx = min(e[0] for e in east)
    going_east = first_west_jidx < first_east_jidx

    if going_east:
        # Arrêt le plus proche à l'ouest (km max < SAINT_NOLFF_KM)
        adj_west = max(west, key=lambda x: x[1])
        # Arrêt le plus proche à l'est (km min > SAINT_NOLFF_KM)
        adj_east = min(east, key=lambda x: x[1])
        _, km_w, st_w = adj_west
        _, km_e, st_e = adj_east
        t_dep = st_w.get("departure_time") or st_w.get("arrival_time")
        t_arr = st_e.get("arrival_time") or st_e.get("departure_time")
        direction = "est"
    else:
        # Sens ouest : arrêt le plus proche à l'est (km min) part en premier
        adj_east = min(east, key=lambda x: x[1])
        adj_west = max(west, key=lambda x: x[1])
        _, km_w, st_w = adj_west
        _, km_e, st_e = adj_east
        t_dep = st_e.get("departure_time") or st_e.get("arrival_time")
        t_arr = st_w.get("arrival_time") or st_w.get("departure_time")
        direction = "ouest"

    if not t_dep or not t_arr:
        return None

    m_dep = hhmmss_to_minutes(t_dep)
    m_arr = hhmmss_to_minutes(t_arr)
    if m_arr < m_dep:
        m_arr += 1440  # passage minuit

    # Fraction kilométrique de Saint-Nolff entre les deux arrêts adjacents
    fraction = (SAINT_NOLFF_KM - km_w) / (km_e - km_w)
    sn_min = m_dep + int(fraction * (m_arr - m_dep))

    return sn_min % 1440, direction


def collect_day_trains(day: datetime, api_key: str) -> list[dict]:
    """
    Collecte tous les trains passant à Saint-Nolff pour un jour donné.

    Interroge toutes les gares-ancres (ANCHOR_STATIONS) des deux côtés du corridor.
    Un train est retenu si son VJ comporte des arrêts de chaque côté de Saint-Nolff
    dans le tableau kilométrique, qu'il s'arrête ou non à Questembert.
    """
    trains = []
    seen_vj_ids: set[str] = set()
    dep_info_cache: dict[str, dict] = {}

    dt_str = day.strftime("%Y%m%dT000000")
    safe_day = day.strftime("%Y%m%d")

    for stop_label, stop_id in ANCHOR_STATIONS.items():
        cache_key = f"dep_{stop_label}_{safe_day}"
        print(f"  Collecte départs {stop_label} {safe_day}…", flush=True)
        data = cached_get(
            cache_key,
            f"stop_areas/{stop_id}/departures",
            api_key,
            {"from_datetime": dt_str, "count": 200, "duration": 86400},
        )

        for dep in data.get("departures", []):
            links = dep.get("links", [])
            vj_link = next((l for l in links if l.get("type") == "vehicle_journey"), None)
            if not vj_link:
                continue

            vj_id = vj_link["id"]
            di = dep.get("display_informations", {})

            if vj_id not in dep_info_cache:
                dep_info_cache[vj_id] = di

            if vj_id in seen_vj_ids:
                continue

            stop_times = get_vehicle_journey_stops(vj_id, api_key)
            if not stop_times:
                continue

            result = estimate_saint_nolff(stop_times)
            if result is None:
                continue  # Ne passe pas par le corridor de Saint-Nolff

            seen_vj_ids.add(vj_id)
            sn_minutes, train_direction = result

            di = dep_info_cache[vj_id]
            train_number = di.get("headsign") or di.get("trip_short_name") or "?"
            physical_mode = di.get("physical_mode", "")
            train_type = parse_train_type(physical_mode, vj_id)

            trains.append({
                "vj_id": vj_id,
                "date": day.date().isoformat(),
                "saint_nolff_minutes": sn_minutes,
                "line": di.get("label", "?"),
                "direction": di.get("direction", "?"),
                "commercial_mode": di.get("commercial_mode", "?"),
                "physical_mode": physical_mode,
                "train_type": train_type,
                "train_number": train_number,
                "train_direction": train_direction,
            })

    return trains


def collect_week_trains(start_date: datetime, api_key: str) -> list[dict]:
    """Collecte les trains pour 7 jours consécutifs."""
    all_trains = []
    for i in range(7):
        day = start_date + timedelta(days=i)
        print(f"Jour {i+1}/7 : {day.strftime('%A %d/%m/%Y')}", flush=True)
        trains = collect_day_trains(day, api_key)
        print(f"  → {len(trains)} trains trouvés", flush=True)
        all_trains.extend(trains)
    return all_trains


# ---------------------------------------------------------------------------
# Résumé textuel
# ---------------------------------------------------------------------------

def save_json(all_trains: list[dict], start_date: datetime, weather: dict):
    """
    Sauvegarde les résultats complets en JSON structuré par jour et demi-journée.
    Fichier : saint_nolff_<YYYYMMDD>.json
    """
    by_day: list[dict] = []

    for day_idx in range(7):
        day = start_date + timedelta(days=day_idx)
        date_str = day.date().isoformat()
        day_name = DAYS_FR[day.weekday()]
        day_weather = weather.get(date_str, {})

        periods_data: list[dict] = []
        for label, h_start, h_end, _ in PERIODS:
            trains_in_period = sorted(
                [t for t in all_trains
                 if t["date"] == date_str and get_period(t["saint_nolff_minutes"])[0] == label],
                key=lambda t: t["saint_nolff_minutes"],
            )
            w = day_weather.get(label, {})
            periods_data.append({
                "period": label,
                "hours": f"{h_start:02d}h-{h_end:02d}h",
                "meteo": {
                    "description": w.get("wmo_desc"),
                    "wmo_code": w.get("wmo_code"),
                    "temp_min_c": w.get("temp_min"),
                    "temp_max_c": w.get("temp_max"),
                    "temp_avg_c": w.get("temp_avg"),
                    "precip_mm": w.get("precip_total"),
                    "wind_avg_kmh": w.get("wind_avg"),
                } if w else None,
                "trains": [
                    {
                        "heure_estimee": f"{t['saint_nolff_minutes'] // 60:02d}h{t['saint_nolff_minutes'] % 60:02d}",
                        "heure_minutes": t["saint_nolff_minutes"],
                        "sens": t["train_direction"],
                        "numero_train": t["train_number"],
                        "type_train": t["train_type"],
                        "ligne": t["line"],
                        "destination": t["direction"],
                        "mode_commercial": t["commercial_mode"],
                        "mode_physique": t["physical_mode"],
                        "vj_id": t["vj_id"],
                    }
                    for t in trains_in_period
                ],
                "total_trains": len(trains_in_period),
            })

        by_day.append({
            "date": date_str,
            "jour": day_name,
            "total_trains": sum(p["total_trains"] for p in periods_data),
            "demi_journees": periods_data,
        })

    output = {
        "generated_at": datetime.now().isoformat(),
        "semaine_du": start_date.date().isoformat(),
        "semaine_au": (start_date + timedelta(days=6)).date().isoformat(),
        "localisation": {
            "nom": "Saint-Nolff",
            "description": "Voie ferrée entre Vannes et Questembert",
            "lat": SAINT_NOLFF_LAT,
            "lon": SAINT_NOLFF_LON,
        },
        "total_semaine": len(all_trains),
        "jours": by_day,
    }

    filename = f"saint_nolff_{start_date.strftime('%Y%m%d')}.json"
    Path(filename).write_text(json.dumps(output, ensure_ascii=False, indent=2))
    print(f"Résultats JSON sauvegardés : {filename}")


def build_text_summary(all_trains: list[dict], start_date: datetime, weather: dict):
    """Affiche un résumé textuel classé par jour et demi-journée, avec météo."""
    print("\n" + "=" * 80)
    print("RÉSUMÉ : Trains passant sur la voie ferrée de Saint-Nolff")
    print(f"Semaine du {start_date.strftime('%d/%m/%Y')} au {(start_date + timedelta(days=6)).strftime('%d/%m/%Y')}")
    print("=" * 80)

    by_day_period: dict[str, dict[str, list]] = {}
    for train in all_trains:
        date = train["date"]
        sn_min = train["saint_nolff_minutes"]
        period_label, _ = get_period(sn_min)
        by_day_period.setdefault(date, {p[0]: [] for p in PERIODS})
        by_day_period[date][period_label].append(train)

    for day_idx in range(7):
        day = start_date + timedelta(days=day_idx)
        date_str = day.date().isoformat()
        day_name = DAYS_FR[day.weekday()]

        print(f"\n{'─' * 80}")
        print(f"  {day_name} {day.strftime('%d/%m/%Y')}")
        print(f"{'─' * 80}")

        day_data = by_day_period.get(date_str, {p[0]: [] for p in PERIODS})
        day_total = sum(len(v) for v in day_data.values())
        day_weather = weather.get(date_str, {})

        for label, h_start, h_end, _ in PERIODS:
            trains_in_period = sorted(
                day_data.get(label, []),
                key=lambda t: t["saint_nolff_minutes"],
            )
            count = len(trains_in_period)

            # Météo de la demi-journée
            w = day_weather.get(label, {})
            if w:
                meteo_str = (
                    f"  {w.get('wmo_icon','?')} {w.get('wmo_desc','?')}"
                    f"  {w.get('temp_min','?')}→{w.get('temp_max','?')}°C"
                    f"  P:{w.get('precip_total','?')}mm"
                    f"  V:{w.get('wind_avg','?')}km/h"
                )
            else:
                meteo_str = ""

            print(f"\n  [{label:12s}] {h_start:02d}h-{h_end:02d}h"
                  f"  ({count} train{'s' if count != 1 else ''}){meteo_str}")
            print(f"  {'─' * 76}")
            print(f"  {'Heure':6s}  {'Sens':8s}  {'N° train':10s}  {'Type':12s}  {'Ligne':6s}  {'Vers'}")
            print(f"  {'─' * 76}")
            for t in trains_in_period:
                h = t["saint_nolff_minutes"] // 60
                m = t["saint_nolff_minutes"] % 60
                arrow = "→ Est  " if t["train_direction"] == "est" else "← Ouest"
                print(
                    f"  {h:02d}h{m:02d}  {arrow}  "
                    f"{t['train_number']:10s}  {t['train_type']:12s}  "
                    f"{t['line']:6s}  {t['direction']}"
                )

        print(f"\n  Total du jour : {day_total} trains")

    print("\n" + "=" * 80)
    print(f"Total semaine : {len(all_trains)} trains")
    print("=" * 80)


# ---------------------------------------------------------------------------
# Visualisation slitscan
# ---------------------------------------------------------------------------

def build_slitscan_image(
    all_trains: list[dict],
    start_date: datetime,
    weather: dict,
    output_path: str = "slitscan_saint_nolff.png",
):
    """
    Génère une image slitscan avec bande météo par demi-journée :
      - Axe X : heure de la journée (0h → 24h)
      - Axe Y : 7 jours (lundi en haut)
      - Chaque passage : trait vertical (orange = est, cyan = ouest)
      - Bande météo sous chaque jour
    """
    IMAGE_WIDTH = 2400
    TRAIN_ROW_H = 80      # hauteur bande trains
    WEATHER_ROW_H = 28    # hauteur bande météo
    DAY_ROW_H = TRAIN_ROW_H + WEATHER_ROW_H
    PADDING_TOP = 70
    PADDING_BOTTOM = 160
    n_days = 7
    total_height = PADDING_TOP + n_days * DAY_ROW_H + PADDING_BOTTOM

    fig, ax = plt.subplots(figsize=(IMAGE_WIDTH / 100, total_height / 100), dpi=100)
    fig.patch.set_facecolor("#0d0d1a")
    ax.set_facecolor("#0d0d1a")
    ax.set_xlim(0, 1)
    ax.set_ylim(0, 1)
    ax.axis("off")

    minutes_total = 1440

    def y_frac(px: float) -> float:
        """Convertit une position en pixels (depuis le haut) en fraction Y matplotlib."""
        return 1 - px / total_height

    # ── Fond demi-journées ─────────────────────────────────────────────────
    for day_idx in range(n_days):
        y_train_top = PADDING_TOP + day_idx * DAY_ROW_H
        y_train_bot = y_train_top + TRAIN_ROW_H
        for _, h_start, h_end, color in PERIODS:
            x0 = h_start * 60 / minutes_total
            x1 = h_end * 60 / minutes_total
            rect = mpatches.FancyBboxPatch(
                (x0, y_frac(y_train_bot)),
                x1 - x0,
                TRAIN_ROW_H / total_height,
                boxstyle="square,pad=0",
                facecolor=color,
                alpha=0.12,
                transform=fig.transFigure,
                figure=fig,
            )
            fig.add_artist(rect)

    # ── Traits de trains ───────────────────────────────────────────────────
    for train in all_trains:
        date_obj = datetime.fromisoformat(train["date"]).date()
        day_idx = (date_obj - start_date.date()).days
        if day_idx < 0 or day_idx >= n_days:
            continue

        sn_min = train["saint_nolff_minutes"]
        x_frac = sn_min / minutes_total
        y_top_px = PADDING_TOP + day_idx * DAY_ROW_H
        y_bot_px = y_top_px + TRAIN_ROW_H

        line_color = "#ff6b35" if train["train_direction"] == "est" else "#00e5ff"
        ax.plot(
            [x_frac, x_frac],
            [y_frac(y_bot_px), y_frac(y_top_px)],
            color=line_color,
            linewidth=1.5,
            alpha=0.85,
            transform=fig.transFigure,
        )

    # ── Bandes météo ───────────────────────────────────────────────────────
    for day_idx in range(n_days):
        day = start_date + timedelta(days=day_idx)
        date_str = day.date().isoformat()
        day_weather = weather.get(date_str, {})
        y_weather_top = PADDING_TOP + day_idx * DAY_ROW_H + TRAIN_ROW_H
        y_weather_mid = y_weather_top + WEATHER_ROW_H / 2

        for label, h_start, h_end, period_color in PERIODS:
            x0 = h_start * 60 / minutes_total
            x1 = h_end * 60 / minutes_total
            x_mid = (x0 + x1) / 2

            # Fond coloré léger
            rect = mpatches.FancyBboxPatch(
                (x0, y_frac(y_weather_top + WEATHER_ROW_H)),
                x1 - x0,
                WEATHER_ROW_H / total_height,
                boxstyle="square,pad=0",
                facecolor=period_color,
                alpha=0.18,
                transform=fig.transFigure,
                figure=fig,
            )
            fig.add_artist(rect)

            w = day_weather.get(label)
            if w:
                temp_str = f"{w.get('temp_min','?')}-{w.get('temp_max','?')}°C"
                precip_str = f"P:{w.get('precip_total','?')}mm"
                wind_str = f"V:{w.get('wind_avg','?')}"
                # Toujours recalculer depuis wmo_code pour éviter les emojis du cache
                icon = WMO_CODES.get(w.get("wmo_code", 0), ("", "", "?"))[2]
                label_text = f"{icon} {temp_str}  {precip_str}  {wind_str}"
            else:
                label_text = "-"

            ax.text(
                x_mid, y_frac(y_weather_mid),
                label_text,
                color="white", fontsize=5.5, ha="center", va="center",
                transform=fig.transFigure,
            )

    # ── Séparateurs horizontaux ─────────────────────────────────────────────
    for day_idx in range(n_days + 1):
        y_px = PADDING_TOP + day_idx * DAY_ROW_H
        ax.plot([0, 1], [y_frac(y_px), y_frac(y_px)],
                color="white", alpha=0.15, linewidth=0.5, transform=fig.transFigure)

    # ── Grille horaire verticale ────────────────────────────────────────────
    grid_top = y_frac(PADDING_TOP)
    grid_bot = y_frac(PADDING_TOP + n_days * DAY_ROW_H)
    for h in range(0, 25, 2):
        x = h / 24
        ax.plot([x, x], [grid_bot, grid_top],
                color="white", alpha=0.07, linewidth=0.5, transform=fig.transFigure)

    # ── Étiquettes des heures ──────────────────────────────────────────────
    y_hour_label = y_frac(PADDING_TOP + n_days * DAY_ROW_H + 16)
    for h in range(0, 25, 2):
        x = h / 24
        ax.text(x, y_hour_label, f"{h:02d}h",
                color="white", fontsize=7.5, ha="center", va="top",
                transform=fig.transFigure)

    # ── Étiquettes des jours ───────────────────────────────────────────────
    for day_idx in range(n_days):
        day = start_date + timedelta(days=day_idx)
        day_name = DAYS_FR[day.weekday()]
        y_mid_px = PADDING_TOP + day_idx * DAY_ROW_H + TRAIN_ROW_H / 2
        ax.text(
            -0.002, y_frac(y_mid_px),
            f"{day_name}\n{day.strftime('%d/%m')}",
            color="white", fontsize=7, ha="right", va="center",
            transform=fig.transFigure,
        )

    # ── Labels demi-journées ───────────────────────────────────────────────
    y_period_label = y_frac(PADDING_TOP + n_days * DAY_ROW_H + 55)
    for label, h_start, h_end, color in PERIODS:
        x_mid = (h_start + h_end) / 2 / 24
        ax.text(x_mid, y_period_label, label,
                color=color, fontsize=9, ha="center", va="top", fontweight="bold",
                transform=fig.transFigure)

    # ── Titre ──────────────────────────────────────────────────────────────
    ax.text(
        0.5, y_frac(12),
        f"Trains passant sur la voie ferrée de Saint-Nolff\n"
        f"Semaine du {start_date.strftime('%d/%m/%Y')} au {(start_date + timedelta(days=6)).strftime('%d/%m/%Y')}",
        color="white", fontsize=11, ha="center", va="top", fontweight="bold",
        transform=fig.transFigure,
    )

    # ── Légende direction ──────────────────────────────────────────────────
    y_legend = y_frac(PADDING_TOP + n_days * DAY_ROW_H + 95)
    ax.plot([0.30, 0.33], [y_legend, y_legend], color="#ff6b35", linewidth=2,
            transform=fig.transFigure)
    ax.text(0.335, y_legend, "→ Est (Questembert/Redon/Rennes)",
            color="white", fontsize=7.5, va="center", transform=fig.transFigure)
    ax.plot([0.58, 0.61], [y_legend, y_legend], color="#00e5ff", linewidth=2,
            transform=fig.transFigure)
    ax.text(0.615, y_legend, "← Ouest (Vannes/Lorient/Quimper)",
            color="white", fontsize=7.5, va="center", transform=fig.transFigure)

    # ── Légende météo ──────────────────────────────────────────────────────
    y_legend2 = y_frac(PADDING_TOP + n_days * DAY_ROW_H + 115)
    ax.text(0.5, y_legend2,
            "Bandes météo (Open-Meteo) : ☀ dégagé  ☔ pluie  ⚡ orage  ❄ neige  ≋ brouillard"
            "  —  P: précip. totale (mm)  V: vent moy. (km/h)",
            color="#aaaaaa", fontsize=6.5, ha="center", va="top",
            transform=fig.transFigure)

    plt.savefig(output_path, bbox_inches="tight", facecolor=fig.get_facecolor(), dpi=100)
    plt.close()
    print(f"Image slitscan sauvegardée : {output_path}")


# ---------------------------------------------------------------------------
# Point d'entrée
# ---------------------------------------------------------------------------

def main():
    load_dotenv()
    api_key = os.getenv("API_KEY", "")
    if not api_key:
        print("Erreur : API_KEY manquante dans le fichier .env")
        sys.exit(1)

    today = datetime.now().replace(hour=0, minute=0, second=0, microsecond=0)
    start_date = today - timedelta(days=today.weekday())  # lundi de la semaine courante
    end_date = start_date + timedelta(days=6)

    print(f"Collecte des trains pour la semaine du {start_date.strftime('%d/%m/%Y')}")
    print(f"Voie ferrée : Saint-Nolff (entre Vannes et Questembert)\n")

    all_trains = collect_week_trains(start_date, api_key)

    print("\nCollecte météo…")
    weather = collect_weather(start_date, end_date)

    build_text_summary(all_trains, start_date, weather)
    build_slitscan_image(all_trains, start_date, weather)
    save_json(all_trains, start_date, weather)


if __name__ == "__main__":
    main()
