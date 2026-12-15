//! La pantalla de configuración mínima: dónde va la credencial, qué se guarda, cómo se borra.
//!
//! Esta pantalla existe porque la ventana **no** tiene ningún campo donde pegar un token, y eso hay
//! que decirlo en vez de dejar a alguien buscándolo. Lo que cuenta es la verdad del repositorio, no
//! una promesa: [`campus_auth::almacen`] guarda la sesión en el llavero del sistema (servicio
//! `mcp-usc`, entrada `moodle-session`) o, si el equipo no tiene llavero, en un archivo privado
//! `0600` dentro de una carpeta `0700` bajo la configuración del usuario; `USC_MOODLE_SESSION` da
//! una sesión suelta para una ejecución. La ventana ni lee ni escribe nada de eso: no tiene código
//! para hacerlo, y esta pantalla solo lo explica.
//!
//! Reglas que se prueban aquí:
//!
//! * **Sin secretos.** Ni un valor, ni una ruta del sistema, ni una cookie, ni un token de ejemplo:
//!   la pantalla habla en abstracto de la credencial que vive en otro sitio.
//! * **Sin acciones que no se puedan cumplir.** No hay ningún botón que borre, guarde o lea una
//!   credencial, porque hoy la ventana no puede hacer ninguna de las tres cosas.
//! * **Sin red y sin telemetría**, y se dice: el texto lo afirma y la ventana no tiene cliente HTTP.

use crate::estado::{Documento, UbicacionCredencial};
use crate::modo::Modo;

/// Lo que la ventana sabe de la credencial. Lo dice el motor, nunca lo lee la ventana.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conocimiento {
    /// No hay motor de acceso en este binario: no hay nada que leer, guardar ni borrar.
    SinMotor,
    /// Los datos son de la demostración: la sesión del documento es inventada.
    Demostracion,
    /// Hay motor y dice que no hay ninguna credencial guardada.
    SinCredencial,
    /// Hay motor y dice que hay una, y dónde está (la ubicación, nunca el valor).
    Guardada(UbicacionCredencial),
}

impl Conocimiento {
    /// Lo que se sabe con el modo del binario y el documento del motor.
    ///
    /// En cerrado y en demostración **no se sabe** qué hay guardado en el equipo, y por eso no se
    /// dice que haya nada: la ventana no lee el llavero ni el archivo privado.
    #[must_use]
    pub fn desde(modo: Modo, documento: &Documento) -> Self {
        match modo {
            Modo::Cerrado => Self::SinMotor,
            Modo::Fixtures => Self::Demostracion,
            Modo::Motor => {
                if documento.sesion_guardada {
                    match documento.credencial {
                        UbicacionCredencial::Ninguna => Self::SinCredencial,
                        ubicacion => Self::Guardada(ubicacion),
                    }
                } else {
                    Self::SinCredencial
                }
            }
        }
    }

    /// La frase que se lee en el primer bloque de la pantalla.
    #[must_use]
    pub fn texto(self) -> &'static str {
        match self {
            Self::SinMotor => {
                "Este binario no trae motor de acceso, así que no hay ninguna credencial que leer, \
                 guardar ni borrar desde aquí. No es un fallo: es el modo cerrado del piloto."
            }
            Self::Demostracion => {
                "En la demostración no hay ninguna credencial: la sesión que enseña el documento es \
                 inventada, como el resto de los datos. En este equipo no se ha guardado nada y \
                 desde esta ventana no se puede guardar."
            }
            Self::SinCredencial => {
                "No hay ninguna credencial guardada en este equipo. Sin credencial el Campus no \
                 contesta datos académicos y esta ventana no se los inventa. No hay nada roto ni \
                 nada que arreglar: se entra cuando quieras, con el motor de acceso."
            }
            Self::Guardada(UbicacionCredencial::Llavero) => {
                "Hay una sesión guardada en el llavero del sistema. Esta ventana no la lee, no la \
                 enseña y no la puede borrar: solo dice dónde está."
            }
            Self::Guardada(UbicacionCredencial::ArchivoPrivado) => {
                "Hay una sesión guardada en el archivo privado de credenciales (permisos 0600 \
                 dentro de una carpeta 0700). Esta ventana no la lee, no la enseña y no la puede \
                 borrar: solo dice dónde está."
            }
            Self::Guardada(UbicacionCredencial::Entorno) => {
                "La sesión viene de una variable de entorno, así que no está guardada en el disco y \
                 no sobrevive a esta ejecución. Esta ventana no la lee: solo dice de dónde sale."
            }
            Self::Guardada(UbicacionCredencial::Peticion) => {
                "La credencial la ha dado quien llamó, para esta ejecución. No está guardada en \
                 ningún sitio y esta ventana no la ve."
            }
            Self::Guardada(UbicacionCredencial::Ninguna) => Self::SinCredencial.texto(),
        }
    }
}

/// Un bloque de la pantalla de configuración: un título y sus párrafos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bloque {
    /// El título del bloque.
    pub titulo: &'static str,
    /// Lo que se lee debajo, párrafo a párrafo.
    pub parrafos: Vec<&'static str>,
}

impl Bloque {
    fn nuevo(titulo: &'static str, parrafos: &[&'static str]) -> Self {
        Self {
            titulo,
            parrafos: parrafos.to_vec(),
        }
    }
}

/// La pantalla de configuración entera, ya resuelta y sin tocar nada del sistema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Configuracion {
    /// El título de la pantalla.
    pub titulo: &'static str,
    /// Los bloques, en orden de lectura. El primero es el estado de la credencial.
    pub bloques: Vec<Bloque>,
}

/// El título de la pantalla, que también es su nombre accesible.
pub const TITULO: &str = "Configuración de la credencial";

impl Configuracion {
    /// La pantalla para lo que se sabe de la credencial.
    #[must_use]
    pub fn nueva(conocimiento: Conocimiento) -> Self {
        Self {
            titulo: TITULO,
            bloques: vec![
                Bloque::nuevo("Tu credencial ahora mismo", &[conocimiento.texto()]),
                Bloque::nuevo(
                    "Dónde se pega el token",
                    &[
                        "Aquí no: esta ventana no tiene ningún campo donde escribir una credencial \
                         y no lo va a tener. No hay cuadro de texto, ni formulario, ni nada que \
                         leer del portapapeles.",
                        "La credencial del Campus se configura en el motor de acceso, que la guarda \
                         en el llavero del sistema (servicio «mcp-usc», entrada «moodle-session») o, \
                         si el equipo no tiene llavero, en el archivo privado de credenciales: \
                         permisos 0600 dentro de una carpeta 0700, en la carpeta de configuración \
                         del usuario.",
                        "Una sesión suelta también se puede pasar por la variable de entorno \
                         USC_MOODLE_SESSION. Eso vale para una ejecución y no se guarda en el disco.",
                    ],
                ),
                Bloque::nuevo(
                    "Qué se guarda y qué no",
                    &[
                        "Se guarda la sesión que emite la web oficial de la USC al entrar, y solo \
                         ella: el valor en el llavero o en el archivo privado, y los metadatos de la \
                         sesión (de quién es y hasta cuándo vale) en un archivo aparte que no lleva \
                         ningún secreto.",
                        "No se guarda la contraseña, ni el aviso del móvil, ni nada del navegador \
                         personal. Esta ventana no guarda nada en ningún sitio: no tiene ni un \
                         archivo propio.",
                    ],
                ),
                Bloque::nuevo(
                    "Cómo se borra",
                    &[
                        "Con la orden de salir del motor de acceso (en el contrato de #40, «log_out»), \
                         que quita la entrada del llavero y la copia privada y sube la generación de \
                         la sesión: lo cerrado no se hereda.",
                        "Esta ventana hoy no puede borrarla: no habla con el llavero ni con el \
                         archivo privado, y no enseña un botón que no haría nada. Si no hay motor, \
                         quedan dos caminos a mano: quitar la entrada «moodle-session» del servicio \
                         «mcp-usc» en el llavero del sistema, o borrar el archivo privado de \
                         credenciales de la carpeta de configuración.",
                    ],
                ),
                Bloque::nuevo(
                    "Sin red y sin telemetría",
                    &[
                        "Esta ventana no manda nada a ninguna parte: ni analítica, ni informes, ni \
                         una sola petición de red. No habla con el Campus, ni con la USC, ni con \
                         nadie; el acceso lo lleva el motor, si lo hay.",
                        "Tampoco escribe un registro de lo que haces en ella: lo que se ve en \
                         pantalla no se guarda en ningún sitio.",
                    ],
                ),
            ],
        }
    }

    /// La pantalla que corresponde a un modo y a un documento del motor.
    #[must_use]
    pub fn desde(modo: Modo, documento: &Documento) -> Self {
        Self::nueva(Conocimiento::desde(modo, documento))
    }

    /// El primer bloque, que es el estado de la credencial.
    #[must_use]
    pub fn estado(&self) -> &Bloque {
        &self.bloques[0]
    }

    /// El texto completo, en orden de lectura. Es lo que se comprueba que no lleva secretos y lo
    /// que contesta `--resumen` sin abrir ventana.
    #[must_use]
    pub fn texto_completo(&self) -> String {
        let mut lineas = vec![self.titulo.to_owned()];
        for bloque in &self.bloques {
            lineas.push(bloque.titulo.to_owned());
            lineas.extend(bloque.parrafos.iter().map(|parrafo| (*parrafo).to_owned()));
        }
        lineas.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn documento_con_sesion(credencial: &str) -> Documento {
        Documento::desde_json(&json!({
            "campus_state": "connected",
            "session": {"present": true, "credential": credencial},
        }))
    }

    #[test]
    fn en_cerrado_no_hay_motor_y_lo_dice_sin_prometer_nada() {
        let configuracion = Configuracion::desde(Modo::Cerrado, &Documento::cargando());
        assert!(configuracion.estado().parrafos[0].contains("no trae motor"));
        assert!(
            configuracion
                .texto_completo()
                .contains("no tiene ningún campo donde escribir una credencial")
        );
    }

    #[test]
    fn la_demostracion_no_hace_pasar_su_sesion_por_una_de_verdad() {
        let documento = documento_con_sesion("keyring");
        let configuracion = Configuracion::desde(Modo::Fixtures, &documento);
        let estado = configuracion.estado().parrafos[0];
        assert!(estado.contains("inventada"), "{estado}");
        assert!(
            !estado.contains("llavero del sistema"),
            "la demostración no puede decir que hay una sesión guardada de verdad: {estado}"
        );
    }

    #[test]
    fn sin_credencial_lo_dice_y_no_lo_pinta_como_un_fallo() {
        let configuracion = Configuracion::desde(Modo::Motor, &Documento::cargando());
        let estado = configuracion.estado().parrafos[0];
        assert!(
            estado.contains("No hay ninguna credencial guardada"),
            "{estado}"
        );
        assert!(estado.contains("No hay nada roto"), "{estado}");
    }

    #[test]
    fn con_credencial_dice_donde_esta_y_nunca_cual_es() {
        for (clave, esperado) in [
            ("keyring", "llavero del sistema"),
            ("private_file", "archivo privado de credenciales"),
            ("environment", "variable de entorno"),
            ("request", "la ha dado quien llamó"),
        ] {
            let documento = documento_con_sesion(clave);
            let configuracion = Configuracion::desde(Modo::Motor, &documento);
            let estado = configuracion.estado().parrafos[0];
            assert!(estado.contains(esperado), "{clave}: {estado}");
        }
    }

    #[test]
    fn una_sesion_presente_sin_ubicacion_se_cuenta_como_sin_credencial() {
        assert_eq!(
            Conocimiento::desde(Modo::Motor, &documento_con_sesion("none")),
            Conocimiento::SinCredencial
        );
        assert_eq!(
            Conocimiento::desde(Modo::Motor, &documento_con_sesion("keyring")),
            Conocimiento::Guardada(UbicacionCredencial::Llavero)
        );
    }

    #[test]
    fn la_pantalla_cuenta_las_cuatro_cosas_que_tiene_que_contar() {
        let configuracion = Configuracion::nueva(Conocimiento::SinCredencial);
        let texto = configuracion.texto_completo();
        for esperado in [
            "Tu credencial ahora mismo",
            "Dónde se pega el token",
            "Qué se guarda y qué no",
            "Cómo se borra",
            "Sin red y sin telemetría",
        ] {
            assert!(texto.contains(esperado), "falta «{esperado}» en:\n{texto}");
        }
        assert!(texto.contains("USC_MOODLE_SESSION"));
        assert!(texto.contains("log_out"));
    }

    #[test]
    fn la_pantalla_no_lleva_secretos_ni_rutas_del_sistema() {
        for conocimiento in [
            Conocimiento::SinMotor,
            Conocimiento::Demostracion,
            Conocimiento::SinCredencial,
            Conocimiento::Guardada(UbicacionCredencial::Llavero),
            Conocimiento::Guardada(UbicacionCredencial::ArchivoPrivado),
            Conocimiento::Guardada(UbicacionCredencial::Entorno),
            Conocimiento::Guardada(UbicacionCredencial::Peticion),
            Conocimiento::Guardada(UbicacionCredencial::Ninguna),
        ] {
            let texto = Configuracion::nueva(conocimiento).texto_completo();
            for prohibido in [
                "wstoken",
                "password",
                "cookie",
                "MoodleSession",
                "Bearer",
                "/Users/",
                "C:\\Users",
                "~/.config",
                "Application Support",
            ] {
                assert!(
                    !texto.contains(prohibido),
                    "{conocimiento:?} lleva «{prohibido}»"
                );
            }
        }
    }

    #[test]
    fn la_pantalla_no_ofrece_ningun_boton_ni_accion() {
        // Los botones los pone la vista, y en esta pantalla solo hay «Volver» y el tema. Aquí se
        // comprueba que el texto de la configuración no promete una acción que la ventana no tiene.
        let texto = Configuracion::nueva(Conocimiento::SinCredencial).texto_completo();
        for promesa in ["Pulsa", "Haz clic", "Pega aquí"] {
            assert!(!texto.contains(promesa), "promete «{promesa}»");
        }
    }
}
