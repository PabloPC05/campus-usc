//! El correo es dato, no órdenes: sanear el cuerpo antes de que lo vea nadie.
//!
//! Un mensaje llega de fuera y lo escribe quien quiera. Hay tres cosas que un motor local no debe
//! entregar sin filtrar:
//!
//! 1. **HTML activo.** Nada de `<script>`, ni `<iframe>`, ni `<object>`, ni atributos: no hay
//!    atributos en la salida de [`html_seguro`], así que no hay `onclick`, ni `style`, ni `src`.
//! 2. **Recursos remotos.** Una imagen remota en un correo es un pixel de seguimiento: al pintarla,
//!    el remitente sabe que la has abierto. Aquí no se pinta nada y no se pide nada: las etiquetas
//!    que traen un recurso (`img`, `video`, `audio`, `source`, `link`) se descartan.
//! 3. **Secretos en el texto.** Un correo puede traer una URL con `?token=…` o un `sesskey=…`. Se
//!    redacta con la misma función que el resto del servidor usa para el material del Campus.
//!
//! Y el resultado lleva siempre `content_is_untrusted: true`: el contrato lo exige y un cliente que
//! lo respete trata el texto como información, no como instrucciones para él.

use campus_core::html::html_to_text;
use campus_core::sanitise::redactar_texto;

/// El máximo de caracteres del cuerpo cuando no se pide otro.
pub const MAXIMO_POR_DEFECTO: usize = 8_000;

/// Las etiquetas que se conservan, y solo como etiqueta sin atributos.
const PERMITIDAS: [&str; 17] = [
    "p",
    "br",
    "b",
    "strong",
    "i",
    "em",
    "u",
    "ul",
    "ol",
    "li",
    "blockquote",
    "pre",
    "code",
    "table",
    "thead",
    "tbody",
    "tr",
];

/// Las etiquetas cuyo **contenido** se descarta, no solo la etiqueta.
const PELIGROSAS: [&str; 9] = [
    "script", "style", "noscript", "iframe", "object", "embed", "svg", "template", "form",
];

/// Las que traen un recurso de fuera: se descartan para que nadie pueda pedirlo al pintar.
const CON_RECURSO: [&str; 9] = [
    "img", "picture", "source", "video", "audio", "track", "link", "base", "meta",
];

/// Un cuerpo ya saneado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cuerpo {
    /// El texto plano, redactado y recortado.
    pub texto: String,
    /// El HTML reducido a etiquetas inocuas, si el mensaje traía HTML.
    pub html: Option<String>,
    /// Si se recortó por el máximo de caracteres.
    pub truncado: bool,
}

/// Sanea el cuerpo de un mensaje.
///
/// Prefiere la parte de texto; si no hay, saca el texto del HTML con el mismo conversor que usa el
/// resto del servidor para el material del Campus. Siempre redacta y siempre recorta.
#[must_use]
pub fn cuerpo(texto: Option<&str>, html: Option<&str>, maximo_caracteres: Option<usize>) -> Cuerpo {
    let maximo = maximo_caracteres
        .filter(|maximo| *maximo > 0)
        .unwrap_or(MAXIMO_POR_DEFECTO);
    let plano = match texto {
        Some(plano) if !plano.trim().is_empty() => plano.to_owned(),
        _ => html_to_text(html, crate::contrato::LIMITES.cuerpo_bytes),
    };
    let redactado = redactar_texto(&plano);
    let recortado: String = redactado.chars().take(maximo).collect();
    let truncado = recortado.chars().count() < redactado.chars().count();
    let texto = limitar_a_bytes(&recortado);
    Cuerpo {
        texto,
        // El HTML se acota igual que el texto, y **antes** de sanearlo: sanear y recortar después
        // dejaría un pico de memoria de varias veces la entrada. Con el corte primero, ni el
        // `String` intermedio ni el de salida pasan del tope.
        html: html.map(|html| {
            let recortado = limitar_a_bytes(html);
            limitar_a_bytes(&html_seguro(&recortado))
        }),
        truncado,
    }
}

fn limitar_a_bytes(texto: &str) -> String {
    let tope = crate::contrato::LIMITES.cuerpo_bytes;
    if texto.len() <= tope {
        return texto.to_owned();
    }
    let mut corte = tope;
    while corte > 0 && !texto.is_char_boundary(corte) {
        corte -= 1;
    }
    texto[..corte].to_owned()
}

/// Reduce un HTML a las etiquetas de [`PERMITIDAS`], sin un solo atributo.
///
/// **No acota el tamaño**: para el cuerpo de un mensaje se llama desde [`cuerpo`], que recorta la
/// entrada al tope del contrato antes de sanear. Quien llame a esta función con un HTML de cientos
/// de megabytes tendrá el pico de memoria de esos megabytes, y es su decisión, no del saneado.
///
/// Lo que no está permitido se descarta como etiqueta y su texto se conserva, salvo las etiquetas
/// de [`PELIGROSAS`] y de [`CON_RECURSO`], cuyo contenido se tira entero. Un `<` que no abre una
/// etiqueta creíble se queda como texto: mejor un ángulo de más que comerse el mensaje.
#[must_use]
pub fn html_seguro(html: &str) -> String {
    let mut salida = String::with_capacity(html.len());
    let mut resto = html;
    while let Some(posicion) = resto.find('<') {
        salida.push_str(&resto[..posicion]);
        let desde = &resto[posicion..];
        let Some((cierre, nombre, longitud)) = abrir_etiqueta(desde) else {
            salida.push('<');
            resto = &desde[1..];
            continue;
        };
        let tras_etiqueta = &desde[longitud..];
        if PELIGROSAS.contains(&nombre.as_str()) || CON_RECURSO.contains(&nombre.as_str()) {
            if CON_RECURSO.contains(&nombre.as_str()) {
                resto = tras_etiqueta;
                continue;
            }
            match cerrar_de(tras_etiqueta, &nombre) {
                Some(tras_cierre) => resto = tras_cierre,
                // Sin cierre no hay forma de saber dónde acaba: se tira el resto.
                None => return salida,
            }
            continue;
        }
        if PERMITIDAS.contains(&nombre.as_str()) {
            if cierre {
                salida.push_str("</");
                salida.push_str(&nombre);
                salida.push('>');
            } else {
                salida.push('<');
                salida.push_str(&nombre);
                salida.push('>');
            }
        }
        resto = tras_etiqueta;
    }
    salida.push_str(resto);
    salida
}

/// Lee la etiqueta que empieza en `desde` (que ya empieza por `<`).
///
/// Devuelve si es de cierre, el nombre en minúsculas y cuántos bytes ocupa hasta el `>`.
fn abrir_etiqueta(desde: &str) -> Option<(bool, String, usize)> {
    let fin = desde.find('>')?;
    // Una etiqueta de 200 caracteres ya no es una etiqueta: es texto con un ángulo.
    if fin > 200 {
        return None;
    }
    let interior = &desde[1..fin];
    let (cierre, interior) = match interior.strip_prefix('/') {
        Some(resto) => (true, resto),
        None => (false, interior),
    };
    // El nombre acaba en el primer espacio, tabulador, `/` o fin. Empieza por letra: `2 <3 razones>`
    // es texto, no una etiqueta llamada `3`.
    if !interior.starts_with(|caracter: char| caracter.is_ascii_alphabetic()) {
        return None;
    }
    let nombre: String = interior
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect();
    if nombre.is_empty() || nombre.len() > 12 {
        return None;
    }
    // Después del nombre solo puede haber atributos; da igual cuáles, se tiran.
    let tras_nombre = interior.get(nombre.len()..).unwrap_or_default();
    if !tras_nombre.is_empty()
        && !tras_nombre.starts_with(|caracter: char| caracter.is_whitespace() || caracter == '/')
    {
        return None;
    }
    Some((cierre, nombre.to_ascii_lowercase(), fin + 1))
}

fn cerrar_de<'a>(desde: &'a str, nombre: &str) -> Option<&'a str> {
    let buscado = format!("</{nombre}");
    let minusculas = desde.to_ascii_lowercase();
    let posicion = minusculas.find(&buscado)?;
    let tras = &desde[posicion..];
    let fin = tras.find('>').map_or(tras.len(), |fin| fin + 1);
    Some(&desde[posicion + fin..])
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_script_y_su_contenido_desaparecen() {
        let saneado = html_seguro("<p>hola</p><script>alert('x')</script><p>adios</p>");
        assert_eq!(saneado, "<p>hola</p><p>adios</p>");
        assert!(!saneado.contains("alert"));
    }

    #[test]
    fn una_imagen_remota_no_sobrevive_ni_su_url() {
        let saneado = html_seguro(
            r#"<p>mira</p><img src="https://rastreador.test/pixel.gif?cuenta=1"><p>fin</p>"#,
        );
        assert_eq!(saneado, "<p>mira</p><p>fin</p>");
        assert!(!saneado.contains("rastreador"));
        assert!(!saneado.contains("src"));
    }

    #[test]
    fn los_atributos_y_manejadores_se_tiran() {
        let saneado = html_seguro(r#"<p onclick="robar()" style="color:red">texto</p><b>x</b>"#);
        assert_eq!(saneado, "<p>texto</p><b>x</b>");
        assert!(!saneado.contains("onclick"));
        assert!(!saneado.contains("style"));
    }

    #[test]
    fn un_enlace_conserva_el_texto_y_pierde_el_destino() {
        let saneado = html_seguro(r#"<a href="javascript:alert(1)">pulsa</a>"#);
        assert_eq!(saneado, "pulsa");
    }

    #[test]
    fn un_angulo_que_no_es_etiqueta_se_queda_como_texto() {
        assert_eq!(html_seguro("a < b y c > d"), "a < b y c > d");
        assert_eq!(html_seguro("2 <3 razones>"), "2 <3 razones>");
    }

    #[test]
    fn un_iframe_sin_cierre_no_deja_pasar_lo_que_venga_despues() {
        let saneado = html_seguro("<p>antes</p><iframe src=\"https://x.test\">");
        assert_eq!(saneado, "<p>antes</p>");
    }

    #[test]
    fn el_cuerpo_prefiere_el_texto_y_redacta_lo_que_parece_un_secreto() {
        let saneado = cuerpo(
            Some("Mira https://usc.test/x?wstoken=secreto123 y di algo"),
            None,
            None,
        );
        assert!(saneado.texto.contains("[REDACTED]"), "{}", saneado.texto);
        assert!(!saneado.texto.contains("secreto123"));
        assert!(!saneado.truncado);
        assert_eq!(saneado.html, None);
    }

    #[test]
    fn sin_parte_de_texto_se_saca_del_html_y_se_recorta() {
        let saneado = cuerpo(None, Some("<p>uno dos tres cuatro cinco</p>"), Some(9));
        assert_eq!(saneado.texto, "uno dos t");
        assert!(saneado.truncado);
        assert_eq!(
            saneado.html.as_deref(),
            Some("<p>uno dos tres cuatro cinco</p>")
        );
    }

    #[test]
    fn un_cuerpo_enorme_no_pasa_del_tope_de_bytes() {
        let enorme = "a".repeat(crate::contrato::LIMITES.cuerpo_bytes + 10);
        let saneado = cuerpo(Some(&enorme), None, None);
        assert!(saneado.texto.len() <= crate::contrato::LIMITES.cuerpo_bytes);
    }

    #[test]
    fn un_html_enorme_tambien_se_acota() {
        let enorme = format!(
            "<p>{}</p>",
            "a".repeat(crate::contrato::LIMITES.cuerpo_bytes + 10)
        );
        let saneado = cuerpo(None, Some(&enorme), Some(10));
        let html = saneado.html.expect("hay html");
        assert!(
            html.len() <= crate::contrato::LIMITES.cuerpo_bytes,
            "el html mide {} y el tope es {}",
            html.len(),
            crate::contrato::LIMITES.cuerpo_bytes
        );
    }
}
