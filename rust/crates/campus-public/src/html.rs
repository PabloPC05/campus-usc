//! Un DOM mínimo: lo justo para portar los selectores que usa el oráculo.
//!
//! El oráculo lee la web pública con BeautifulSoup y selectores CSS. Traer un motor de CSS
//! completo sería una dependencia grande para cuatro páginas, así que aquí hay un árbol
//! tolerante y un intérprete de selectores con el subconjunto que de verdad aparece en
//! `public_web.py`, `degree_catalog.py`, `study_plans.py`, `exam_calendar.py` y
//! `class_timetables.py`:
//!
//! - etiqueta, `.clase`, `#id`, `[atributo]` y `[atributo=valor]`;
//! - `:not(...)` con un compuesto dentro, `:scope` para el nodo de contexto;
//! - descendencia (espacio), hijo directo (`>`) y grupos separados por comas.
//!
//! Lo que **no** hay, y por eso está escrito: `~`, `+`, pseudoclases de posición, comodines de
//! atributo y especificidad. Si un parser futuro necesita uno de esos, el port tiene que
//! añadirlo aquí a mano en vez de fingir que lo entiende.
//!
//! El texto se extrae con la regla de `get_text(separador, strip=True)`: cada nodo de texto
//! recortado, los vacíos fuera, y el separador entre los que quedan.

use std::collections::BTreeMap;

/// Un documento ya analizado. El nodo raíz no es un elemento del HTML.
#[derive(Debug, Clone, Default)]
pub struct Documento {
    raiz: Nodo,
}

/// Un nodo del árbol: una etiqueta con atributos y contenido.
#[derive(Debug, Clone, Default)]
pub struct Nodo {
    etiqueta: String,
    atributos: BTreeMap<String, String>,
    hijos: Vec<Hijo>,
    orden: usize,
}

/// Lo que puede colgar de un nodo: texto o otro nodo.
#[derive(Debug, Clone)]
pub enum Hijo {
    /// Texto ya desescapado, tal y como lo vería un navegador.
    Texto(String),
    /// Un elemento.
    Nodo(Nodo),
}

impl Hijo {
    /// El nodo, si este hijo lo es.
    #[must_use]
    pub fn como_nodo(&self) -> Option<&Nodo> {
        match self {
            Self::Nodo(nodo) => Some(nodo),
            Self::Texto(_) => None,
        }
    }
}

impl Nodo {
    /// El nombre de la etiqueta, en minúsculas.
    #[must_use]
    pub fn etiqueta(&self) -> &str {
        &self.etiqueta
    }

    /// Un atributo, con el nombre en minúsculas.
    #[must_use]
    pub fn atributo(&self, nombre: &str) -> Option<&str> {
        self.atributos.get(nombre).map(String::as_str)
    }

    /// La posición en el documento: sirve para devolver los resultados en orden.
    #[must_use]
    pub fn orden(&self) -> usize {
        self.orden
    }

    /// Los hijos de este nodo, en orden.
    #[must_use]
    pub fn hijos(&self) -> &[Hijo] {
        &self.hijos
    }

    /// Los hijos que son nodos.
    pub fn nodos(&self) -> impl Iterator<Item = &Nodo> {
        self.hijos.iter().filter_map(Hijo::como_nodo)
    }

    /// Todos los descendientes, en orden de documento, sin contarse a sí mismo.
    pub fn descendientes(&self) -> Vec<&Nodo> {
        let mut salida = Vec::new();
        self.acumular_descendientes(&mut salida);
        salida
    }

    fn acumular_descendientes<'a>(&'a self, salida: &mut Vec<&'a Nodo>) {
        for hijo in &self.hijos {
            if let Hijo::Nodo(nodo) = hijo {
                salida.push(nodo);
                nodo.acumular_descendientes(salida);
            }
        }
    }

    /// `get_text(separador, strip=True)` de BeautifulSoup.
    #[must_use]
    pub fn texto(&self, separador: &str, recortar: bool) -> String {
        let mut partes = Vec::new();
        self.acumular_textos(&mut partes);
        if recortar {
            partes = partes
                .into_iter()
                .map(|parte| parte.trim().to_owned())
                .filter(|parte| !parte.is_empty())
                .collect();
        }
        partes.join(separador)
    }

    fn acumular_textos(&self, salida: &mut Vec<String>) {
        for hijo in &self.hijos {
            match hijo {
                Hijo::Texto(texto) => {
                    if !texto.is_empty() {
                        salida.push(texto.clone());
                    }
                }
                Hijo::Nodo(nodo) => nodo.acumular_textos(salida),
            }
        }
    }

    /// ¿Tiene esta clase entre sus atributos `class`?
    #[must_use]
    pub fn tiene_clase(&self, clase: &str) -> bool {
        self.clases().any(|propia| propia == clase)
    }

    /// Las clases del nodo, separadas por espacios.
    pub fn clases(&self) -> impl Iterator<Item = &str> {
        self.atributo("class")
            .unwrap_or_default()
            .split_whitespace()
    }

    /// El primer descendiente con esa etiqueta (`find`).
    #[must_use]
    pub fn buscar(&self, etiqueta: &str) -> Option<&Nodo> {
        self.descendientes()
            .into_iter()
            .find(|nodo| nodo.etiqueta == etiqueta)
    }

    /// Los descendientes con alguna de esas etiquetas (`find_all`, con `recursive`).
    ///
    /// `directos` replica `recursive=False`: solo los hijos inmediatos.
    #[must_use]
    pub fn todos(&self, etiquetas: &[&str], directos: bool) -> Vec<&Nodo> {
        let candidatos: Vec<&Nodo> = if directos {
            self.nodos().collect()
        } else {
            self.descendientes()
        };
        candidatos
            .into_iter()
            .filter(|nodo| etiquetas.is_empty() || etiquetas.contains(&nodo.etiqueta.as_str()))
            .collect()
    }

    /// Como [`Nodo::todos`], exigiendo además una clase (`class_=` del oráculo).
    #[must_use]
    pub fn todos_con_clase(&self, etiquetas: &[&str], clase: &str, directos: bool) -> Vec<&Nodo> {
        self.todos(etiquetas, directos)
            .into_iter()
            .filter(|nodo| nodo.tiene_clase(clase))
            .collect()
    }

    /// `select`: los descendientes que casan con el selector, en orden de documento.
    #[must_use]
    pub fn seleccionar(&self, selector: &str) -> Vec<&Nodo> {
        let grupos = analizar_selector(selector);
        let mut encontrados: Vec<&Nodo> = Vec::new();
        for grupo in &grupos {
            for nodo in self.evaluar(grupo) {
                if !encontrados.iter().any(|previo| std::ptr::eq(*previo, nodo)) {
                    encontrados.push(nodo);
                }
            }
        }
        encontrados.sort_by_key(|nodo| nodo.orden);
        encontrados
    }

    fn evaluar<'a>(&'a self, pasos: &[Paso]) -> Vec<&'a Nodo> {
        let Some(primero) = pasos.first() else {
            return Vec::new();
        };
        let mut actual: Vec<&Nodo> = if primero.compuesto.es_scope {
            vec![self]
        } else {
            self.descendientes()
                .into_iter()
                .filter(|nodo| primero.compuesto.casa(nodo, Some(self)))
                .collect()
        };
        for paso in &pasos[1..] {
            let mut siguiente: Vec<&Nodo> = Vec::new();
            for nodo in &actual {
                match paso.combinador {
                    Combinador::Descendiente => {
                        for candidato in nodo.descendientes() {
                            if paso.compuesto.casa(candidato, Some(self)) {
                                siguiente.push(candidato);
                            }
                        }
                    }
                    Combinador::Hijo => {
                        for candidato in nodo.nodos() {
                            if paso.compuesto.casa(candidato, Some(self)) {
                                siguiente.push(candidato);
                            }
                        }
                    }
                }
            }
            actual = siguiente;
        }
        actual
    }
}

impl Documento {
    /// Analiza el HTML con un árbol tolerante: sin autocerrado agresivo, solo el que necesita
    /// el marcado escrito a mano (`<li>` sin cerrar, `<tr>` sin cerrar).
    #[must_use]
    pub fn analizar(html: &str) -> Self {
        let mut raiz = Nodo {
            etiqueta: String::from("#documento"),
            ..Nodo::default()
        };
        let mut contador = 0_usize;
        let mut pila: Vec<Nodo> = Vec::new();
        pila.push(std::mem::take(&mut raiz));
        let mut resto = html;
        while !resto.is_empty() {
            if let Some(posicion) = resto.find('<') {
                if posicion > 0 {
                    meter_texto(&mut pila, &resto[..posicion]);
                }
                let candidato = &resto[posicion..];
                if let Some(tras) = saltar_comentario(candidato) {
                    resto = tras;
                    continue;
                }
                if let Some(tras) = saltar_doctype(candidato) {
                    resto = tras;
                    continue;
                }
                if let Some((nombre, autocerrada, atributos, tras)) = abrir_etiqueta(candidato) {
                    // Autocerrado del marcado escrito a mano: un `<li>` cierra el anterior.
                    if autocierra_al_abrir(&pila, &nombre) {
                        cerrar_hasta(&mut pila, &nombre);
                    }
                    let nodo = Nodo {
                        etiqueta: nombre.clone(),
                        atributos,
                        hijos: Vec::new(),
                        orden: contador,
                    };
                    contador += 1;
                    if autocerrada || es_vacia(&nombre) {
                        if let Some(actual) = pila.last_mut() {
                            actual.hijos.push(Hijo::Nodo(nodo));
                        }
                    } else if es_texto_crudo(&nombre) {
                        let (contenido, despues) = partir_texto_crudo(tras, &nombre);
                        let mut nodo = nodo;
                        if !contenido.is_empty() {
                            nodo.hijos.push(Hijo::Texto(contenido.to_owned()));
                        }
                        if let Some(actual) = pila.last_mut() {
                            actual.hijos.push(Hijo::Nodo(nodo));
                        }
                        resto = despues;
                        continue;
                    } else {
                        pila.push(nodo);
                    }
                    resto = tras;
                    continue;
                }
                if let Some((nombre, tras)) = cerrar_etiqueta(candidato) {
                    cerrar_hasta(&mut pila, &nombre);
                    resto = tras;
                    continue;
                }
                // Un `<` que no abre nada es texto, como en `html.parser`.
                meter_texto(&mut pila, "<");
                resto = &candidato[1..];
                continue;
            }
            meter_texto(&mut pila, resto);
            resto = "";
        }
        while pila.len() > 1 {
            if let (Some(cerrado), Some(actual)) = (pila.pop(), pila.last_mut()) {
                actual.hijos.push(Hijo::Nodo(cerrado));
            }
        }
        Self {
            raiz: pila.pop().unwrap_or_default(),
        }
    }

    /// El nodo raíz del documento.
    #[must_use]
    pub fn raiz(&self) -> &Nodo {
        &self.raiz
    }

    /// `select` sobre el documento entero.
    #[must_use]
    pub fn seleccionar(&self, selector: &str) -> Vec<&Nodo> {
        self.raiz.seleccionar(selector)
    }

    /// El primer elemento con esa etiqueta.
    #[must_use]
    pub fn buscar(&self, etiqueta: &str) -> Option<&Nodo> {
        self.raiz.buscar(etiqueta)
    }

    /// Todos los elementos con alguna de esas etiquetas.
    #[must_use]
    pub fn todos(&self, etiquetas: &[&str], directos: bool) -> Vec<&Nodo> {
        self.raiz.todos(etiquetas, directos)
    }

    /// Una copia sin las etiquetas indicadas y su contenido (`decompose` del oráculo).
    #[must_use]
    pub fn sin_etiquetas(&self, etiquetas: &[&str]) -> Self {
        fn recorrer(nodo: &mut Nodo, etiquetas: &[&str]) {
            nodo.hijos.retain(|hijo| match hijo {
                Hijo::Nodo(interno) => !etiquetas.contains(&interno.etiqueta.as_str()),
                Hijo::Texto(_) => true,
            });
            for hijo in &mut nodo.hijos {
                if let Hijo::Nodo(interno) = hijo {
                    recorrer(interno, etiquetas);
                }
            }
        }
        let mut copia = self.clone();
        recorrer(&mut copia.raiz, etiquetas);
        copia
    }
}

fn meter_texto(pila: &mut [Nodo], texto: &str) {
    let desescapado = desescapar(texto);
    if desescapado.is_empty() {
        return;
    }
    if let Some(actual) = pila.last_mut() {
        actual.hijos.push(Hijo::Texto(desescapado));
    }
}

fn cerrar_hasta(pila: &mut Vec<Nodo>, nombre: &str) {
    let Some(posicion) = pila.iter().rposition(|nodo| nodo.etiqueta == nombre) else {
        return;
    };
    if posicion == 0 {
        return;
    }
    while pila.len() > posicion {
        if let (Some(cerrado), Some(actual)) = (pila.pop(), pila.last_mut()) {
            actual.hijos.push(Hijo::Nodo(cerrado));
        }
    }
}

fn autocierra_al_abrir(pila: &[Nodo], nombre: &str) -> bool {
    let Some(actual) = pila.last() else {
        return false;
    };
    match nombre {
        "li" | "dt" | "dd" | "option" => actual.etiqueta == nombre,
        "td" | "th" => matches!(actual.etiqueta.as_str(), "td" | "th"),
        "tr" => actual.etiqueta == "tr",
        "thead" | "tbody" | "tfoot" => {
            matches!(actual.etiqueta.as_str(), "thead" | "tbody" | "tfoot")
        }
        "p" => actual.etiqueta == "p",
        _ => false,
    }
}

fn es_vacia(nombre: &str) -> bool {
    matches!(
        nombre,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn es_texto_crudo(nombre: &str) -> bool {
    matches!(nombre, "script" | "style" | "textarea" | "title")
}

fn saltar_comentario(texto: &str) -> Option<&str> {
    if !texto.starts_with("<!--") {
        return None;
    }
    texto.find("-->").map(|cierre| &texto[cierre + 3..])
}

fn saltar_doctype(texto: &str) -> Option<&str> {
    let minusculas = texto.to_ascii_lowercase();
    if !(minusculas.starts_with("<!doctype") || texto.starts_with("<?")) {
        return None;
    }
    texto.find('>').map(|cierre| &texto[cierre + 1..])
}

fn partir_texto_crudo<'a>(texto: &'a str, nombre: &str) -> (&'a str, &'a str) {
    let cierre = format!("</{nombre}");
    let minusculas = texto.to_ascii_lowercase();
    match minusculas.find(&cierre) {
        Some(posicion) => {
            let despues = &texto[posicion..];
            let resto = despues.find('>').map_or("", |fin| &despues[fin + 1..]);
            (&texto[..posicion], resto)
        }
        None => (texto, ""),
    }
}

fn abrir_etiqueta(texto: &str) -> Option<(String, bool, BTreeMap<String, String>, &str)> {
    if !texto.starts_with('<') {
        return None;
    }
    let cuerpo = &texto[1..];
    let primer = cuerpo.chars().next()?;
    if !primer.is_ascii_alphabetic() {
        return None;
    }
    let fin = fin_de_etiqueta(texto)?;
    let interior = &texto[1..fin];
    let autocerrada = interior.trim_end().ends_with('/');
    let interior = interior.trim_end().trim_end_matches('/');
    let mut partes = interior.splitn(2, char::is_whitespace);
    let nombre = partes.next().unwrap_or_default().to_ascii_lowercase();
    let atributos = analizar_atributos(partes.next().unwrap_or_default());
    Some((nombre, autocerrada, atributos, &texto[fin + 1..]))
}

fn cerrar_etiqueta(texto: &str) -> Option<(String, &str)> {
    if !texto.starts_with("</") {
        return None;
    }
    let fin = texto.find('>')?;
    let nombre = texto[2..fin].trim().to_ascii_lowercase();
    if nombre.is_empty() {
        return None;
    }
    Some((nombre, &texto[fin + 1..]))
}

fn fin_de_etiqueta(texto: &str) -> Option<usize> {
    let mut comillas: Option<char> = None;
    for (indice, caracter) in texto.char_indices().skip(1) {
        match (comillas, caracter) {
            (Some(abierta), actual) if actual == abierta => comillas = None,
            (None, '"' | '\'') => comillas = Some(caracter),
            (None, '>') => return Some(indice),
            _ => {}
        }
    }
    None
}

fn analizar_atributos(texto: &str) -> BTreeMap<String, String> {
    let mut atributos = BTreeMap::new();
    let mut resto = texto.trim();
    while !resto.is_empty() {
        let Some(igual) = resto.find('=') else {
            for trozo in resto.split_whitespace() {
                atributos.insert(trozo.to_ascii_lowercase(), String::new());
            }
            break;
        };
        let nombre = resto[..igual].trim();
        // Un `=` dentro de otro atributo sin nombre: se descarta hasta el siguiente espacio.
        if nombre.is_empty() || nombre.contains(char::is_whitespace) {
            let salto = resto.find(char::is_whitespace).unwrap_or(resto.len());
            resto = resto[salto..].trim_start();
            continue;
        }
        let tras_igual = resto[igual + 1..].trim_start();
        let Some(primero) = tras_igual.chars().next() else {
            atributos.insert(nombre.to_ascii_lowercase(), String::new());
            break;
        };
        if primero == '"' || primero == '\'' {
            let contenido = &tras_igual[1..];
            let Some(cierre) = contenido.find(primero) else {
                atributos.insert(nombre.to_ascii_lowercase(), desescapar(contenido));
                break;
            };
            atributos.insert(
                nombre.to_ascii_lowercase(),
                desescapar(&contenido[..cierre]),
            );
            resto = contenido[cierre + 1..].trim_start();
        } else {
            let salto = tras_igual
                .find(char::is_whitespace)
                .unwrap_or(tras_igual.len());
            atributos.insert(
                nombre.to_ascii_lowercase(),
                desescapar(&tras_igual[..salto]),
            );
            resto = tras_igual[salto..].trim_start();
        }
    }
    atributos
}

/// Una pasada de `html.unescape`, que es lo que hace el analizador del oráculo.
fn desescapar(texto: &str) -> String {
    if !texto.contains('&') {
        return texto.to_owned();
    }
    let mut salida = String::with_capacity(texto.len());
    let mut resto = texto;
    while let Some(posicion) = resto.find('&') {
        salida.push_str(&resto[..posicion]);
        let candidato = &resto[posicion..];
        if let Some((caracter, consumido)) = decodificar_entidad(candidato) {
            salida.push(caracter);
            resto = &candidato[consumido..];
        } else {
            salida.push('&');
            resto = &candidato[1..];
        }
    }
    salida.push_str(resto);
    salida
}

fn decodificar_entidad(texto: &str) -> Option<(char, usize)> {
    let cuerpo = &texto[1..];
    let punto_coma = cuerpo.find(';')?;
    if punto_coma > 32 {
        return None;
    }
    let nombre = &cuerpo[..punto_coma];
    let consumido = punto_coma + 2;
    if let Some(numero) = nombre.strip_prefix('#') {
        let codigo = if let Some(hexadecimal) = numero.strip_prefix(['x', 'X']) {
            u32::from_str_radix(hexadecimal, 16).ok()?
        } else {
            numero.parse::<u32>().ok()?
        };
        return Some((char::from_u32(codigo).unwrap_or('\u{fffd}'), consumido));
    }
    ENTIDADES
        .iter()
        .find(|(clave, _)| *clave == nombre)
        .map(|(_, caracter)| (*caracter, consumido))
}

/// Las mismas entidades que `campus_core::html`, copiadas aquí para no tocar el crate del
/// piloto: las dos tablas describen el mismo subconjunto y los dorados las cubren.
const ENTIDADES: [(&str, char); 60] = [
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("apos", '\''),
    ("nbsp", '\u{a0}'),
    ("iexcl", '¡'),
    ("iquest", '¿'),
    ("laquo", '«'),
    ("raquo", '»'),
    ("ndash", '–'),
    ("mdash", '—'),
    ("hellip", '…'),
    ("middot", '·'),
    ("bull", '•'),
    ("deg", '°'),
    ("ordf", 'ª'),
    ("ordm", 'º'),
    ("times", '×'),
    ("divide", '÷'),
    ("plusmn", '±'),
    ("euro", '€'),
    ("pound", '£'),
    ("yen", '¥'),
    ("cent", '¢'),
    ("sect", '§'),
    ("para", '¶'),
    ("copy", '©'),
    ("reg", '®'),
    ("trade", '™'),
    ("frac12", '½'),
    ("frac14", '¼'),
    ("frac34", '¾'),
    ("sup1", '¹'),
    ("sup2", '²'),
    ("sup3", '³'),
    ("micro", 'µ'),
    ("agrave", 'à'),
    ("aacute", 'á'),
    ("acirc", 'â'),
    ("atilde", 'ã'),
    ("auml", 'ä'),
    ("ccedil", 'ç'),
    ("egrave", 'è'),
    ("eacute", 'é'),
    ("ecirc", 'ê'),
    ("euml", 'ë'),
    ("igrave", 'ì'),
    ("iacute", 'í'),
    ("icirc", 'î'),
    ("iuml", 'ï'),
    ("ntilde", 'ñ'),
    ("ograve", 'ò'),
    ("oacute", 'ó'),
    ("ocirc", 'ô'),
    ("otilde", 'õ'),
    ("ouml", 'ö'),
    ("ugrave", 'ù'),
    ("uacute", 'ú'),
    ("uuml", 'ü'),
];

// --- selectores --------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Combinador {
    Descendiente,
    Hijo,
}

#[derive(Debug, Clone)]
struct Paso {
    combinador: Combinador,
    compuesto: Compuesto,
}

#[derive(Debug, Clone, Default)]
struct Compuesto {
    etiqueta: Option<String>,
    id: Option<String>,
    clases: Vec<String>,
    atributos: Vec<(String, Option<String>)>,
    negaciones: Vec<Compuesto>,
    es_scope: bool,
}

impl Compuesto {
    fn casa(&self, nodo: &Nodo, contexto: Option<&Nodo>) -> bool {
        if self.es_scope {
            return contexto.is_some_and(|actual| std::ptr::eq(actual, nodo));
        }
        if self
            .etiqueta
            .as_ref()
            .is_some_and(|etiqueta| &nodo.etiqueta != etiqueta)
        {
            return false;
        }
        if self
            .id
            .as_ref()
            .is_some_and(|id| nodo.atributo("id") != Some(id.as_str()))
        {
            return false;
        }
        for clase in &self.clases {
            if !nodo.tiene_clase(clase) {
                return false;
            }
        }
        for (nombre, valor) in &self.atributos {
            match (nodo.atributo(nombre), valor) {
                (None, _) => return false,
                (Some(actual), Some(esperado)) if actual != esperado => return false,
                _ => {}
            }
        }
        !self
            .negaciones
            .iter()
            .any(|negacion| negacion.casa(nodo, contexto))
    }
}

fn analizar_selector(selector: &str) -> Vec<Vec<Paso>> {
    let mut grupos = Vec::new();
    for grupo in partir_por_comas(selector) {
        let pasos = analizar_grupo(grupo.trim());
        if !pasos.is_empty() {
            grupos.push(pasos);
        }
    }
    grupos
}

fn partir_por_comas(selector: &str) -> Vec<&str> {
    let mut partes = Vec::new();
    let mut profundidad = 0_i32;
    let mut inicio = 0_usize;
    for (indice, caracter) in selector.char_indices() {
        match caracter {
            '(' | '[' => profundidad += 1,
            ')' | ']' => profundidad -= 1,
            ',' if profundidad == 0 => {
                partes.push(&selector[inicio..indice]);
                inicio = indice + 1;
            }
            _ => {}
        }
    }
    partes.push(&selector[inicio..]);
    partes
}

fn analizar_grupo(grupo: &str) -> Vec<Paso> {
    let mut pasos: Vec<Paso> = Vec::new();
    let mut combinador = Combinador::Descendiente;
    let mut resto = grupo.trim();
    while !resto.is_empty() {
        resto = resto.trim_start();
        if resto.starts_with('>') {
            combinador = Combinador::Hijo;
            resto = resto[1..].trim_start();
            continue;
        }
        let (compuesto, consumido) = leer_compuesto(resto);
        if consumido == 0 {
            break;
        }
        pasos.push(Paso {
            combinador,
            compuesto,
        });
        combinador = Combinador::Descendiente;
        resto = &resto[consumido..];
    }
    pasos
}

/// Cuántos bytes de identificador CSS (ASCII) hay a partir de `inicio`.
fn fin_identificador(bytes: &[u8], inicio: usize) -> usize {
    let mut fin = inicio;
    while fin < bytes.len()
        && (bytes[fin].is_ascii_alphanumeric() || bytes[fin] == b'-' || bytes[fin] == b'_')
    {
        fin += 1;
    }
    fin
}

fn leer_compuesto(texto: &str) -> (Compuesto, usize) {
    let mut compuesto = Compuesto::default();
    let bytes = texto.as_bytes();
    let fin_etiqueta = fin_identificador(bytes, 0);
    let mut indice = fin_etiqueta;
    if fin_etiqueta > 0 {
        compuesto.etiqueta = Some(texto[..fin_etiqueta].to_ascii_lowercase());
    }
    while indice < bytes.len() {
        match bytes[indice] {
            b'.' | b'#' => {
                let es_clase = bytes[indice] == b'.';
                let inicio = indice + 1;
                let fin = fin_identificador(bytes, inicio);
                if fin == inicio {
                    break;
                }
                let nombre = texto[inicio..fin].to_owned();
                if es_clase {
                    compuesto.clases.push(nombre);
                } else {
                    compuesto.id = Some(nombre);
                }
                indice = fin;
            }
            b'[' => {
                let Some(cierre) = texto[indice..].find(']') else {
                    return (compuesto, texto.len());
                };
                let interior = &texto[indice + 1..indice + cierre];
                let (nombre, valor) = match interior.find('=') {
                    Some(igual) => {
                        let valor = interior[igual + 1..]
                            .trim()
                            .trim_matches('"')
                            .trim_matches('\'');
                        (
                            interior[..igual].trim().to_ascii_lowercase(),
                            Some(valor.to_owned()),
                        )
                    }
                    None => (interior.trim().to_ascii_lowercase(), None),
                };
                compuesto.atributos.push((nombre, valor));
                indice += cierre + 1;
            }
            b':' => {
                let resto = &texto[indice..];
                if resto.starts_with(":scope") {
                    compuesto.es_scope = true;
                    indice += ":scope".len();
                    continue;
                }
                if let Some(interior) = resto.strip_prefix(":not(") {
                    let Some(cierre) = interior.find(')') else {
                        return (compuesto, texto.len());
                    };
                    let (negado, _) = leer_compuesto(&interior[..cierre]);
                    compuesto.negaciones.push(negado);
                    indice += ":not(".len() + cierre + 1;
                    continue;
                }
                // Una pseudoclase que este intérprete no entiende: se anota como atributo
                // imposible para que ninguna casación silenciosa la dé por buena.
                compuesto
                    .atributos
                    .push((String::from("data-pseudoclase-no-soportada"), None));
                let salto = resto.find([' ', '>']).unwrap_or(resto.len());
                indice += salto;
            }
            _ => break,
        }
    }
    (compuesto, indice)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn analiza_y_encuentra_por_etiqueta_clase_e_id() {
        let documento = Documento::analizar(
            "<main><section class=\"org-tier\"><article class=\"ml-banner is-studies\">\
             <a href=\"/x\" class=\"banner-link\"><h2 class=\"at-title\">Grao</h2></a>\
             </article></section></main>",
        );
        assert_eq!(documento.seleccionar("h2.at-title").len(), 1);
        assert_eq!(documento.seleccionar("main section.org-tier").len(), 1);
        assert_eq!(
            documento.seleccionar("article.ml-banner.is-studies").len(),
            1
        );
        assert_eq!(
            documento
                .seleccionar("article.ml-banner.is-studies:not(.is-meta)")
                .len(),
            1
        );
        assert!(
            documento
                .seleccionar("article.ml-banner.is-studies:not(.is-studies)")
                .is_empty()
        );
        assert_eq!(documento.seleccionar("a[href]").len(), 1);
    }

    #[test]
    fn respeta_el_hijo_directo_y_el_scope() {
        let documento = Documento::analizar(
            "<section><div class=\"tier-content\"><article class=\"ml-banner\">\
             <a class=\"banner-link\" href=\"/a\">A</a></article></div></section>",
        );
        let seccion = documento.buscar("section").expect("hay section");
        assert_eq!(
            seccion
                .seleccionar(":scope > .tier-content article.ml-banner")
                .len(),
            1
        );
        assert_eq!(seccion.seleccionar(":scope > article").len(), 0);
        let articulo = documento.buscar("article").expect("hay article");
        assert_eq!(
            articulo.seleccionar(":scope > a.banner-link[href]").len(),
            1
        );
    }

    #[test]
    fn el_texto_une_con_el_separador_y_descarta_vacios() {
        let documento = Documento::analizar("<p> uno <b>dos</b>  <i> tres </i></p>");
        let parrafo = documento.buscar("p").expect("hay p");
        assert_eq!(parrafo.texto(" ", true), "uno dos tres");
        assert_eq!(parrafo.texto("|", false), " uno |dos|  | tres ");
    }

    #[test]
    fn desescapa_una_sola_vez_al_analizar() {
        let documento = Documento::analizar("<p>Redes &amp;amp; Sistemas &aacute;gil</p>");
        let parrafo = documento.buscar("p").expect("hay p");
        assert_eq!(parrafo.texto("", true), "Redes &amp; Sistemas ágil");
    }

    #[test]
    fn el_marcado_sin_cerrar_no_rompe_el_arbol() {
        let documento = Documento::analizar("<ul><li>uno<li>dos</ul><table><tr><td>a<td>b</table>");
        assert_eq!(documento.seleccionar("li").len(), 2);
        assert_eq!(documento.seleccionar("td").len(), 2);
        let celdas = documento.seleccionar("table tr td");
        assert_eq!(celdas.len(), 2);
    }

    #[test]
    fn devuelve_los_resultados_en_orden_de_documento() {
        let documento = Documento::analizar("<h2>b</h2><p>c</p><h1>a</h1>");
        let etiquetas: Vec<&str> = documento
            .seleccionar("h1, h2, p")
            .iter()
            .map(|nodo| nodo.etiqueta())
            .collect();
        assert_eq!(etiquetas, vec!["h2", "p", "h1"]);
    }

    #[test]
    fn sin_etiquetas_elimina_el_subarbol() {
        let documento = Documento::analizar("<div><script>x()</script><p>hola</p></div>");
        let limpio = documento.sin_etiquetas(&["script"]);
        assert!(limpio.buscar("script").is_none());
        assert_eq!(limpio.buscar("p").expect("hay p").texto(" ", true), "hola");
    }
}
