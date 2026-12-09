//! What people call a kind of object: "pharmacy" finds every amenity=pharmacy, named or not.
//!
//! English words apply everywhere, the others in the shards of countries where the language is spoken.
//! Adding a language is adding a column here.
use crate::text::DE;

type Row = (&'static str, &'static str, &'static [&'static str], &'static [&'static str]);

// (key, value, English, German)
const ROWS: &[Row] = &[
    ("shop", "supermarket", &["supermarket", "grocery"], &["supermarkt", "lebensmittel"]),
    ("shop", "convenience", &["convenience", "grocery"], &["nahversorger", "greissler", "lebensmittel"]),
    ("amenity", "pharmacy", &["pharmacy", "chemist", "drugstore"], &["apotheke"]),
    ("amenity", "fuel", &["fuel", "gas", "petrol"], &["tankstelle"]),
    ("amenity", "hospital", &["hospital"], &["krankenhaus", "spital", "klinik"]),
    ("amenity", "clinic", &["clinic"], &["klinik", "ambulanz"]),
    ("shop", "bakery", &["bakery"], &["backerei", "backer"]),
    ("amenity", "restaurant", &["restaurant"], &["restaurant", "gasthaus", "lokal"]),
    ("amenity", "cafe", &["cafe", "coffee"], &["cafe", "kaffeehaus", "kaffee"]),
    ("amenity", "bar", &["bar"], &["bar", "lokal"]),
    ("amenity", "pub", &["pub"], &["pub", "beisl", "kneipe", "lokal"]),
    ("amenity", "biergarten", &["biergarten"], &["biergarten", "gastgarten"]),
    ("amenity", "fast_food", &["fast food"], &["imbiss", "fastfood"]),
    ("amenity", "ice_cream", &["ice cream"], &["eis", "eissalon", "eisdiele"]),
    ("amenity", "bank", &["bank"], &["bank"]),
    ("amenity", "atm", &["atm", "cash"], &["bankomat", "geldautomat"]),
    ("amenity", "post_office", &["post office", "post"], &["post", "postamt", "postfiliale"]),
    ("amenity", "police", &["police"], &["polizei"]),
    ("amenity", "fire_station", &["fire station"], &["feuerwehr"]),
    ("amenity", "townhall", &["town hall", "city hall"], &["rathaus", "gemeindeamt"]),
    ("amenity", "parking", &["parking", "car park"], &["parkplatz", "parkhaus", "garage"]),
    ("amenity", "toilets", &["toilets", "toilet", "restroom"], &["wc", "toilette"]),
    ("amenity", "place_of_worship", &["church", "mosque", "temple", "synagogue"], &["kirche"]),
    ("amenity", "school", &["school"], &["schule"]),
    ("amenity", "kindergarten", &["kindergarten", "preschool"], &["kindergarten"]),
    ("amenity", "university", &["university"], &["universitat", "uni"]),
    ("amenity", "library", &["library"], &["bibliothek", "bucherei"]),
    ("amenity", "cinema", &["cinema", "movie theater"], &["kino"]),
    ("amenity", "theatre", &["theatre", "theater"], &["theater"]),
    ("amenity", "doctors", &["doctor", "doctors"], &["arzt"]),
    ("amenity", "dentist", &["dentist"], &["zahnarzt"]),
    ("amenity", "veterinary", &["vet", "veterinary"], &["tierarzt"]),
    ("amenity", "charging_station", &["charging station", "charger"], &["ladestation"]),
    ("amenity", "bicycle_rental", &["bike rental", "bicycle rental"], &["leihrad", "radverleih"]),
    ("amenity", "car_wash", &["car wash"], &["waschanlage"]),
    ("amenity", "taxi", &["taxi"], &["taxi", "taxistand"]),
    ("amenity", "marketplace", &["market"], &["markt"]),
    ("amenity", "embassy", &["embassy"], &["botschaft"]),
    ("office", "diplomatic", &["embassy"], &["botschaft"]),
    ("amenity", "drinking_water", &["drinking water"], &["trinkbrunnen", "trinkwasser"]),
    ("tourism", "hotel", &["hotel"], &["hotel"]),
    ("tourism", "hostel", &["hostel"], &["hostel", "jugendherberge"]),
    ("tourism", "guest_house", &["guest house"], &["pension", "gasthof"]),
    ("tourism", "museum", &["museum"], &["museum"]),
    ("tourism", "zoo", &["zoo"], &["zoo", "tiergarten"]),
    ("tourism", "viewpoint", &["viewpoint"], &["aussicht", "aussichtspunkt"]),
    ("tourism", "camp_site", &["campsite", "camping"], &["campingplatz", "camping"]),
    ("shop", "hairdresser", &["hairdresser", "barber"], &["friseur", "frisor"]),
    ("shop", "chemist", &["chemist", "drugstore"], &["drogerie"]),
    ("shop", "doityourself", &["hardware store", "diy"], &["baumarkt"]),
    ("shop", "hardware", &["hardware store"], &["baumarkt"]),
    ("shop", "butcher", &["butcher"], &["fleischer", "fleischhauer", "metzger"]),
    ("shop", "kiosk", &["kiosk"], &["trafik", "kiosk"]),
    ("shop", "tobacco", &["tobacco"], &["trafik", "tabak"]),
    ("shop", "florist", &["florist", "flowers"], &["blumen", "florist"]),
    ("shop", "books", &["bookshop", "bookstore", "books"], &["buchhandlung", "bucher"]),
    ("shop", "optician", &["optician"], &["optiker"]),
    ("shop", "mall", &["mall", "shopping centre"], &["einkaufszentrum"]),
    ("shop", "bicycle", &["bike shop", "bicycle shop"], &["fahrradgeschaft", "radgeschaft"]),
    ("leisure", "playground", &["playground"], &["spielplatz"]),
    ("leisure", "swimming_pool", &["swimming pool", "pool"], &["bad", "schwimmbad", "hallenbad", "freibad"]),
    ("leisure", "water_park", &["water park"], &["bad", "schwimmbad"]),
    ("amenity", "public_bath", &["bath"], &["bad", "schwimmbad"]),
    ("leisure", "park", &["park"], &["park"]),
    ("leisure", "fitness_centre", &["gym", "fitness"], &["fitness", "fitnessstudio"]),
    ("railway", "station", &["station", "train station"], &["bahnhof", "station"]),
    ("railway", "halt", &["station", "train station"], &["bahnhof", "station"]),
    ("public_transport", "station", &["station"], &["station"]),
    ("highway", "bus_stop", &["bus stop"], &["haltestelle", "station"]),
    ("railway", "tram_stop", &["tram stop"], &["haltestelle", "station"]),
    ("public_transport", "platform", &["stop"], &["haltestelle", "station"]),
    ("public_transport", "stop_position", &["stop"], &["haltestelle", "station"]),
    ("aeroway", "aerodrome", &["airport"], &["flughafen", "flugplatz"]),
    ("natural", "peak", &["peak", "mountain"], &["gipfel", "berg"]),
];

/// The category words of a class under a shard's languages, as written (not yet folded).
pub fn words(key: &str, value: &str, langs: u32) -> Vec<&'static str> {
    let mut out = Vec::new();
    for (k, v, en, de) in ROWS {
        if *k == key && *v == value {
            out.extend_from_slice(en);
            if langs & DE != 0 {
                out.extend_from_slice(de);
            }
        }
    }
    out
}
