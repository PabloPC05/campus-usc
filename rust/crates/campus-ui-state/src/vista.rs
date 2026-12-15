//! La vista: lo que la cáscara pinta, ya decidido.
//!
//! `Vista` no es un toolkit ni un modelo de dominio: es la lista de cosas que van en pantalla,
//! con su rol, su nombre accesible y si están habilitadas. La cáscara gráfica no elige textos ni
//! estados; recorre esta lista. Eso permite probar la interfaz entera sin abrir una ventana, y
//! permite cambiar de toolkit sin tocar una palabra.

use crate::estado::{Documento, EstadoPantalla, Tono};
use crate::fallos::Fallo;
use crate::permisos::{Peticion, Veredicto};
use crate::teclado::{ClaveSecundaria, Foco, IdFoco};
use crate::tema::Tema;

/// Qué pinta un botón.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RolBoton {
    /// La acción principal: entrar, descargar el navegador.
    Principal,
    /// Una acción secundaria.
    Secundaria,
    /// Aprobar una escritura.
    Aprobar,
    /// Rechazar una escritura.
    Rechazar,
    /// Cambiar de tema.
    Tema,
}

/// Un botón, listo para pintar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Boton {
    /// Su identidad de foco.
    pub id: IdFoco,
    /// La clave del contrato (`log_in`, `log_out`, `approve`, …).
    pub clave: String,
    /// Lo que se lee dentro del botón.
    pub texto: String,
    /// El nombre accesible, que añade contexto cuando el texto solo no basta.
    pub nombre_accesible: String,
    /// Qué pinta.
    pub rol: RolBoton,
    /// Si está habilitado (un botón deshabilitado no está en el anillo de foco).
    pub habilitado: bool,
    /// Si tiene el foco ahora mismo.
    pub enfocado: bool,
}

/// Una de las dos conexiones, lista para pintar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilaVista {
    /// El título de la fila.
    pub titulo: String,
    /// La frase corta del estado.
    pub valor: String,
    /// La explicación.
    pub detalle: String,
    /// El nombre accesible: título y valor en una línea.
    pub nombre_accesible: String,
    /// El tono, para el color.
    pub tono: Tono,
}

/// Todo lo que hace falta para pintar la pantalla una vez.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vista {
    /// El título de la ventana.
    pub titulo: String,
    /// Qué se puede ofrecer.
    pub pantalla: EstadoPantalla,
    /// La explicación de encima de los botones.
    pub explicacion: String,
    /// Las dos conexiones, ya con su nombre accesible.
    pub conexiones: Vec<FilaVista>,
    /// Los avisos.
    pub avisos: Vec<String>,
    /// El título del bloque de escrituras.
    pub escrituras_titulo: String,
    /// La explicación del bloque de escrituras.
    pub escrituras_detalle: String,
    /// Si las escrituras están activadas.
    pub escrituras_activas: bool,
    /// Los botones, en orden de foco.
    pub botones: Vec<Boton>,
    /// La petición de escritura que hay que decidir, si hay una.
    pub peticion: Option<Peticion>,
    /// El fallo que se está enseñando, si hay uno.
    pub fallo: Option<Fallo>,
    /// La línea de actividad («Probando la cuenta recordada…»), si hay una.
    pub actividad: Option<String>,
    /// El tema puesto.
    pub tema: Tema,
}

/// Lo que entra para construir una vista.
#[derive(Debug, Clone, Copy)]
pub struct Entrada<'a> {
    /// El documento del motor.
    pub documento: &'a Documento,
    /// Qué está enfocado.
    pub enfocado: Option<IdFoco>,
    /// La petición de escritura, si la hay.
    pub peticion: Option<&'a Peticion>,
    /// El tema.
    pub tema: Tema,
    /// El fallo que se enseña.
    pub fallo: Option<&'a Fallo>,
    /// La línea de actividad.
    pub actividad: Option<&'a str>,
}

impl Vista {
    /// Construye la vista de un documento.
    #[must_use]
    pub fn desde(entrada: Entrada<'_>) -> Self {
        let documento = entrada.documento;
        let mut botones = Vec::new();
        let bloqueado = entrada.peticion.is_some();
        if !bloqueado {
            if let Some(principal) = documento.accion_principal() {
                botones.push(Boton {
                    id: IdFoco::Principal,
                    clave: principal.clave.clone(),
                    texto: principal.texto.clone(),
                    nombre_accesible: principal.texto.clone(),
                    rol: RolBoton::Principal,
                    habilitado: documento.pantalla != EstadoPantalla::Ocupado,
                    enfocado: false,
                });
            }
            for (posicion, secundaria) in documento.secundarias.iter().enumerate() {
                let posicion = u8::try_from(posicion).unwrap_or(u8::MAX);
                let id =
                    IdFoco::Secundaria(ClaveSecundaria::desde_clave(&secundaria.clave, posicion));
                botones.push(Boton {
                    id,
                    clave: secundaria.clave.clone(),
                    texto: secundaria.texto.clone(),
                    nombre_accesible: secundaria.texto.clone(),
                    rol: RolBoton::Secundaria,
                    habilitado: true,
                    enfocado: false,
                });
            }
        }
        if let Some(peticion) = entrada.peticion {
            let contexto = peticion.resumen.clone();
            botones.push(Boton {
                id: IdFoco::Aprobar,
                clave: Veredicto::Aprobar.clave().to_owned(),
                texto: "Aprobar esta escritura".to_owned(),
                nombre_accesible: format!("Aprobar esta escritura: {contexto}"),
                rol: RolBoton::Aprobar,
                habilitado: peticion.tiene_vista_previa(),
                enfocado: false,
            });
            botones.push(Boton {
                id: IdFoco::Rechazar,
                clave: Veredicto::Rechazar.clave().to_owned(),
                texto: "Rechazar".to_owned(),
                nombre_accesible: format!("Rechazar esta escritura: {contexto}"),
                rol: RolBoton::Rechazar,
                habilitado: true,
                enfocado: false,
            });
        }
        botones.push(Boton {
            id: IdFoco::Tema,
            clave: "cambiar_tema".to_owned(),
            texto: entrada.tema.etiqueta().to_owned(),
            nombre_accesible: entrada.tema.nombre_accesible(),
            rol: RolBoton::Tema,
            habilitado: true,
            enfocado: false,
        });
        let enfocado = entrada.enfocado;
        for boton in &mut botones {
            boton.enfocado = enfocado == Some(boton.id);
        }
        Self {
            titulo: documento.titulo.clone(),
            pantalla: documento.pantalla,
            explicacion: documento.explicacion.clone(),
            conexiones: documento
                .conexiones
                .iter()
                .map(|conexion| FilaVista {
                    titulo: conexion.id.titulo().to_owned(),
                    valor: conexion.valor.clone(),
                    detalle: conexion.detalle.clone(),
                    nombre_accesible: conexion.nombre_accesible(),
                    tono: conexion.tono,
                })
                .collect(),
            avisos: documento.avisos.clone(),
            escrituras_titulo: documento.escrituras.titulo.clone(),
            escrituras_detalle: documento.escrituras.detalle.clone(),
            escrituras_activas: documento.escrituras.activas,
            botones,
            peticion: entrada.peticion.cloned(),
            fallo: entrada.fallo.cloned(),
            actividad: entrada.actividad.map(str::to_owned),
            tema: entrada.tema,
        }
    }

    /// El anillo de foco que corresponde a esta vista: solo los botones habilitados.
    #[must_use]
    pub fn orden_de_foco(&self) -> Vec<IdFoco> {
        self.botones
            .iter()
            .filter(|boton| boton.habilitado)
            .map(|boton| boton.id)
            .collect()
    }

    /// El botón enfocado, si hay uno.
    #[must_use]
    pub fn boton_enfocado(&self) -> Option<&Boton> {
        self.botones.iter().find(|boton| boton.enfocado)
    }

    /// El texto completo de la pantalla, en orden de lectura. Sirve para comprobar que no se
    /// cuela nada que no deba, y como resumen para quien no ve la ventana.
    #[must_use]
    pub fn texto_completo(&self) -> String {
        let mut lineas = vec![self.titulo.clone()];
        if !self.explicacion.is_empty() {
            lineas.push(self.explicacion.clone());
        }
        for fila in &self.conexiones {
            lineas.push(fila.nombre_accesible.clone());
            lineas.push(fila.detalle.clone());
        }
        lineas.extend(self.avisos.iter().cloned());
        if let Some(actividad) = &self.actividad {
            lineas.push(actividad.clone());
        }
        if let Some(fallo) = &self.fallo {
            lineas.push(fallo.texto());
            if let Some(arreglo) = fallo.arreglo {
                lineas.push(arreglo.texto().to_owned());
            }
        }
        if let Some(peticion) = &self.peticion {
            lineas.push(peticion.nombre_accesible());
        }
        lineas.push(format!(
            "{}: {}",
            self.escrituras_titulo, self.escrituras_detalle
        ));
        for boton in &self.botones {
            lineas.push(boton.texto.clone());
        }
        lineas.join("\n")
    }
}

/// El anillo de foco de una vista, ya construido.
#[must_use]
pub fn foco_de(vista: &Vista) -> Foco {
    Foco::nuevo(vista.orden_de_foco())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::estado::Documento;
    use crate::permisos::{IdPeticion, Peticion};
    use crate::teclado::{ClaveSecundaria, IdFoco};
    use serde_json::json;

    fn documento() -> Documento {
        Documento::desde_json(&json!({
            "title": "Entrar en el Campus",
            "state": "ready",
            "explanation": "La contraseña se escribe en la web de la USC.",
            "primary": {"action": "log_in", "text": "Entrar en el Campus"},
            "secondary": [
                {"action": "log_out", "text": "Cerrar la sesión de este equipo"},
                {"action": "use_safari", "text": "Usar la sesión de Safari (opcional)"}
            ],
            "notices": ["La primera vez siempre abre la ventana oficial."],
            "writes": {"enabled": false},
            "campus_state": "disconnected",
            "session": {"present": false, "credential": "none"}
        }))
    }

    fn vista(enfocado: Option<IdFoco>, peticion: Option<&Peticion>) -> Vista {
        Vista::desde(Entrada {
            documento: &documento(),
            enfocado,
            peticion,
            tema: Tema::Claro,
            fallo: None,
            actividad: None,
        })
    }

    #[test]
    fn la_vista_lleva_la_principal_las_secundarias_y_el_tema() {
        let vista = vista(Some(IdFoco::Principal), None);
        let textos: Vec<&str> = vista
            .botones
            .iter()
            .map(|boton| boton.texto.as_str())
            .collect();
        assert_eq!(
            textos,
            vec![
                "Entrar en el Campus",
                "Cerrar la sesión de este equipo",
                "Usar la sesión de Safari (opcional)",
                "Tema: claro",
            ]
        );
        assert_eq!(
            vista.boton_enfocado().map(|boton| boton.id),
            Some(IdFoco::Principal)
        );
    }

    #[test]
    fn el_orden_de_foco_es_el_de_la_vista_y_solo_con_botones_habilitados() {
        let vista = vista(None, None);
        let orden = vista.orden_de_foco();
        assert_eq!(orden.len(), 4);
        assert_eq!(
            orden[1],
            IdFoco::Secundaria(ClaveSecundaria::Salir),
            "la segunda debe ser la segunda del contrato, no la tercera"
        );
        assert_eq!(orden[3], IdFoco::Tema);
    }

    #[test]
    fn con_una_peticion_el_foco_se_queda_en_aprobar_y_rechazar() {
        let peticion = Peticion::nueva(
            IdPeticion::nueva(1),
            "enviar_mensaje",
            "Enviar un mensaje a la profesora",
            vec![("asunto".to_owned(), "Duda".to_owned())],
            100,
        );
        let vista = vista(None, Some(&peticion));
        let orden = vista.orden_de_foco();
        assert_eq!(orden, vec![IdFoco::Aprobar, IdFoco::Rechazar, IdFoco::Tema]);
        assert_eq!(
            vista.peticion.as_ref().map(|peticion| peticion.id.numero()),
            Some(1)
        );
    }

    #[test]
    fn una_peticion_sin_vista_previa_deja_aprobar_deshabilitado() {
        let peticion = Peticion::nueva(IdPeticion::nueva(2), "enviar_mensaje", "", Vec::new(), 100);
        let vista = vista(None, Some(&peticion));
        let aprobar = vista
            .botones
            .iter()
            .find(|boton| boton.id == IdFoco::Aprobar)
            .expect("hay botón de aprobar");
        assert!(!aprobar.habilitado);
        assert!(!vista.orden_de_foco().contains(&IdFoco::Aprobar));
        let rechazar = vista
            .botones
            .iter()
            .find(|boton| boton.id == IdFoco::Rechazar)
            .expect("hay botón de rechazar");
        assert!(rechazar.habilitado);
    }

    #[test]
    fn un_estado_ocupado_deshabilita_la_principal_y_lo_dice() {
        let mut documento = documento();
        documento.pantalla = EstadoPantalla::Ocupado;
        let vista = Vista::desde(Entrada {
            documento: &documento,
            enfocado: None,
            peticion: None,
            tema: Tema::Oscuro,
            fallo: None,
            actividad: Some("Abriendo la web oficial de la USC…"),
        });
        let principal = vista
            .botones
            .iter()
            .find(|boton| boton.id == IdFoco::Principal)
            .expect("el botón sigue en pantalla");
        assert!(!principal.habilitado);
        assert!(!vista.orden_de_foco().contains(&IdFoco::Principal));
        assert!(vista.texto_completo().contains("Abriendo la web oficial"));
        assert_eq!(vista.tema, Tema::Oscuro);
    }

    #[test]
    fn el_nombre_accesible_de_aprobar_dice_qué_se_aprueba() {
        let peticion = Peticion::nueva(
            IdPeticion::nueva(3),
            "enviar_mensaje",
            "Enviar un mensaje a la profesora",
            vec![("asunto".to_owned(), "Duda".to_owned())],
            100,
        );
        let vista = vista(None, Some(&peticion));
        let aprobar = vista
            .botones
            .iter()
            .find(|boton| boton.id == IdFoco::Aprobar)
            .expect("hay botón de aprobar");
        assert!(
            aprobar
                .nombre_accesible
                .contains("Enviar un mensaje a la profesora")
        );
        assert_ne!(aprobar.nombre_accesible, "Aprobar esta escritura");
    }

    #[test]
    fn el_texto_completo_dice_el_estado_de_las_dos_conexiones_y_las_escrituras() {
        let vista = vista(None, None);
        let texto = vista.texto_completo();
        assert!(texto.contains("Campus Virtual: Sin conexión"), "{texto}");
        assert!(
            texto.contains("Correo de la USC: No configurado (opcional)"),
            "{texto}"
        );
        assert!(texto.contains("Escrituras académicas desactivadas"));
    }

    #[test]
    fn cada_boton_tiene_nombre_y_clave() {
        let vista = vista(None, None);
        for boton in &vista.botones {
            assert_ne!(boton.texto.trim(), "");
            assert_ne!(boton.nombre_accesible.trim(), "");
            assert_ne!(boton.clave.trim(), "");
        }
    }
}
