//! La vista: lo que la cáscara pinta, ya decidido.
//!
//! `Vista` no es un toolkit ni un modelo de dominio: es la lista de cosas que van en pantalla,
//! con su rol, su nombre accesible y si están habilitadas. La cáscara gráfica no elige textos ni
//! estados; recorre esta lista. Eso permite probar la interfaz entera sin abrir una ventana, y
//! permite cambiar de toolkit sin tocar una palabra.

use crate::configuracion::Configuracion;
use crate::estado::{Documento, EstadoPantalla, Tono};
use crate::fallos::Fallo;
use crate::modo::Modo;
use crate::permisos::{Peticion, Veredicto};
use crate::teclado::{ClaveSecundaria, Foco, IdFoco};
use crate::tema::Tema;

/// Qué pantalla se está pintando. Son dos y no más: la del estado con sus acciones y la de la
/// configuración de la credencial, que no necesita sesión y por eso existe en los tres modos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pantalla {
    /// El estado de las dos conexiones y lo que se puede pedir al motor.
    #[default]
    Principal,
    /// Dónde va la credencial, qué se guarda y cómo se borra.
    Configuracion,
}

impl Pantalla {
    /// La clave estable de la pantalla, para el foco y para las pruebas.
    #[must_use]
    pub fn clave(self) -> &'static str {
        match self {
            Self::Principal => "principal",
            Self::Configuracion => "configuracion",
        }
    }
}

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
    /// Cambiar de pantalla. No habla con el motor: no es una orden del contrato.
    Navegacion,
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
    /// Qué pantalla es.
    pub pantalla: Pantalla,
    /// El modo del binario: lo primero que se dice, antes de ofrecer nada.
    pub modo: Modo,
    /// La etiqueta del modo, que se pinta como insignia.
    pub modo_etiqueta: String,
    /// La explicación del modo.
    pub modo_detalle: String,
    /// Qué se puede ofrecer.
    pub pantalla_estado: EstadoPantalla,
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
    /// La pantalla de configuración, con lo que se sabe de la credencial.
    pub configuracion: Configuracion,
    /// El tema puesto.
    pub tema: Tema,
}

/// Lo que entra para construir una vista.
#[derive(Debug, Clone, Copy)]
pub struct Entrada<'a> {
    /// El documento del motor.
    pub documento: &'a Documento,
    /// El modo del binario.
    pub modo: Modo,
    /// Qué pantalla se pinta.
    pub pantalla: Pantalla,
    /// Lo que se sabe de la credencial.
    pub configuracion: &'a Configuracion,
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

/// Los botones de una pantalla, en orden de foco.
///
/// Se construyen aquí y no en la cáscara por la misma razón que todo lo demás: qué se ofrece es una
/// decisión de esta crate. En modo cerrado no hay ninguna orden del motor; en la pantalla de
/// configuración, solo volver; y el tema está siempre.
fn botones_de(entrada: Entrada<'_>) -> Vec<Boton> {
    let documento = entrada.documento;
    let mut botones = Vec::new();
    // En la pantalla de configuración no hay ninguna orden del motor: solo se vuelve y se
    // cambia el tema. Es lo único que hace falta, y lo único que la ventana puede cumplir.
    if entrada.pantalla == Pantalla::Configuracion {
        botones.push(Boton {
            id: IdFoco::Volver,
            clave: "volver".to_owned(),
            texto: "Volver al estado".to_owned(),
            nombre_accesible: "Volver al estado".to_owned(),
            rol: RolBoton::Navegacion,
            habilitado: true,
            enfocado: false,
        });
    }
    let bloqueado = entrada.peticion.is_some();
    if entrada.pantalla == Pantalla::Principal && !bloqueado {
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
            let id = IdFoco::Secundaria(ClaveSecundaria::desde_clave(&secundaria.clave, posicion));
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
    if entrada.pantalla == Pantalla::Principal
        && let Some(peticion) = entrada.peticion
    {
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
    // La configuración de la credencial no necesita sesión, así que se ofrece en los tres
    // modos y también mientras hay una escritura esperando: es la única salida que la ventana
    // puede cumplir siempre. Va antes del tema para que el anillo de foco acabe en lo de siempre.
    if entrada.pantalla == Pantalla::Principal {
        botones.push(Boton {
            id: IdFoco::Configuracion,
            clave: "abrir_configuracion".to_owned(),
            texto: "Configuración de la credencial".to_owned(),
            nombre_accesible: "Configuración de la credencial".to_owned(),
            rol: RolBoton::Navegacion,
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
    botones
}

impl Vista {
    /// Construye la vista de un documento.
    #[must_use]
    pub fn desde(entrada: Entrada<'_>) -> Self {
        let documento = entrada.documento;
        let botones = botones_de(entrada);
        Self {
            titulo: documento.titulo.clone(),
            pantalla: entrada.pantalla,
            modo: entrada.modo,
            modo_etiqueta: entrada.modo.etiqueta().to_owned(),
            modo_detalle: entrada.modo.detalle().to_owned(),
            pantalla_estado: documento.pantalla,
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
            peticion: if entrada.pantalla == Pantalla::Principal {
                entrada.peticion.cloned()
            } else {
                None
            },
            fallo: entrada.fallo.cloned(),
            actividad: entrada.actividad.map(str::to_owned),
            configuracion: entrada.configuracion.clone(),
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
        let mut lineas = vec![self.titulo.clone(), self.modo_etiqueta.clone()];
        lineas.push(self.modo_detalle.clone());
        if self.pantalla == Pantalla::Configuracion {
            lineas.push(self.configuracion.titulo.to_owned());
            for bloque in &self.configuracion.bloques {
                lineas.push(bloque.titulo.to_owned());
                lineas.extend(bloque.parrafos.iter().map(|parrafo| (*parrafo).to_owned()));
            }
            for boton in &self.botones {
                lineas.push(boton.texto.clone());
            }
            return lineas.join("\n");
        }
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
    use crate::configuracion::Conocimiento;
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

    fn configuracion() -> Configuracion {
        Configuracion::nueva(Conocimiento::Demostracion)
    }

    fn vista(enfocado: Option<IdFoco>, peticion: Option<&Peticion>) -> Vista {
        let configuracion = configuracion();
        Vista::desde(Entrada {
            documento: &documento(),
            modo: Modo::Fixtures,
            pantalla: Pantalla::Principal,
            configuracion: &configuracion,
            enfocado,
            peticion,
            tema: Tema::Claro,
            fallo: None,
            actividad: None,
        })
    }

    fn vista_cerrada() -> Vista {
        let documento = Documento::cerrado();
        let configuracion = Configuracion::nueva(Conocimiento::SinMotor);
        Vista::desde(Entrada {
            documento: &documento,
            modo: Modo::Cerrado,
            pantalla: Pantalla::Principal,
            configuracion: &configuracion,
            enfocado: None,
            peticion: None,
            tema: Tema::Claro,
            fallo: None,
            actividad: None,
        })
    }

    fn vista_de_configuracion() -> Vista {
        let documento = Documento::cerrado();
        let configuracion = Configuracion::nueva(Conocimiento::SinMotor);
        Vista::desde(Entrada {
            documento: &documento,
            modo: Modo::Cerrado,
            pantalla: Pantalla::Configuracion,
            configuracion: &configuracion,
            enfocado: None,
            peticion: None,
            tema: Tema::Claro,
            fallo: None,
            actividad: None,
        })
    }

    fn textos(vista: &Vista) -> Vec<&str> {
        vista
            .botones
            .iter()
            .map(|boton| boton.texto.as_str())
            .collect()
    }

    #[test]
    fn la_vista_lleva_la_principal_las_secundarias_la_configuracion_y_el_tema() {
        let vista = vista(Some(IdFoco::Principal), None);
        assert_eq!(
            textos(&vista),
            vec![
                "Entrar en el Campus",
                "Cerrar la sesión de este equipo",
                "Usar la sesión de Safari (opcional)",
                "Configuración de la credencial",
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
        assert_eq!(orden.len(), 5);
        assert_eq!(
            orden[1],
            IdFoco::Secundaria(ClaveSecundaria::Salir),
            "la segunda debe ser la segunda del contrato, no la tercera"
        );
        assert_eq!(orden[3], IdFoco::Configuracion);
        assert_eq!(orden[4], IdFoco::Tema);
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
        assert_eq!(
            orden,
            vec![
                IdFoco::Aprobar,
                IdFoco::Rechazar,
                IdFoco::Configuracion,
                IdFoco::Tema
            ]
        );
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
        let configuracion = configuracion();
        let vista = Vista::desde(Entrada {
            documento: &documento,
            modo: Modo::Fixtures,
            pantalla: Pantalla::Principal,
            configuracion: &configuracion,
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
        for vista in [vista(None, None), vista_cerrada(), vista_de_configuracion()] {
            for boton in &vista.botones {
                assert_ne!(boton.texto.trim(), "");
                assert_ne!(boton.nombre_accesible.trim(), "");
                assert_ne!(boton.clave.trim(), "");
            }
        }
    }

    #[test]
    fn el_modo_va_en_la_vista_antes_que_cualquier_oferta() {
        let vista = vista(None, None);
        assert_eq!(vista.modo, Modo::Fixtures);
        assert!(
            vista.modo_etiqueta.contains("demostración"),
            "{}",
            vista.modo_etiqueta
        );
        let texto = vista.texto_completo();
        let lineas: Vec<&str> = texto.lines().collect();
        assert_eq!(
            lineas[1], vista.modo_etiqueta,
            "la insignia del modo va justo debajo del título"
        );
    }

    #[test]
    fn en_modo_cerrado_no_hay_ninguna_accion_del_motor() {
        let vista = vista_cerrada();
        assert_eq!(vista.modo, Modo::Cerrado);
        for boton in &vista.botones {
            assert!(
                matches!(boton.rol, RolBoton::Navegacion | RolBoton::Tema),
                "el modo cerrado ofrece «{}», que es una orden del motor",
                boton.texto
            );
        }
        assert_eq!(
            vista.orden_de_foco(),
            vec![IdFoco::Configuracion, IdFoco::Tema]
        );
        assert!(vista.texto_completo().contains("no trae motor de acceso"));
    }

    #[test]
    fn la_pantalla_de_configuracion_solo_ofrece_volver_y_el_tema() {
        let vista = vista_de_configuracion();
        assert_eq!(vista.pantalla, Pantalla::Configuracion);
        assert_eq!(textos(&vista), vec!["Volver al estado", "Tema: claro"]);
        assert_eq!(vista.orden_de_foco(), vec![IdFoco::Volver, IdFoco::Tema]);
        let texto = vista.texto_completo();
        assert!(texto.contains("Dónde se pega el token"), "{texto}");
        assert!(texto.contains("Cómo se borra"), "{texto}");
        assert!(
            !texto.contains("Campus Virtual:"),
            "la configuración no repite el estado de las conexiones"
        );
    }

    #[test]
    fn una_peticion_pendiente_no_se_cuela_en_la_pantalla_de_configuracion() {
        let peticion = Peticion::nueva(
            IdPeticion::nueva(4),
            "enviar_mensaje",
            "Enviar un mensaje a la profesora",
            vec![("asunto".to_owned(), "Duda".to_owned())],
            100,
        );
        let documento = documento();
        let configuracion = configuracion();
        let vista = Vista::desde(Entrada {
            documento: &documento,
            modo: Modo::Fixtures,
            pantalla: Pantalla::Configuracion,
            configuracion: &configuracion,
            enfocado: None,
            peticion: Some(&peticion),
            tema: Tema::Claro,
            fallo: None,
            actividad: None,
        });
        assert!(vista.peticion.is_none());
        assert!(
            !vista
                .botones
                .iter()
                .any(|boton| boton.id == IdFoco::Aprobar)
        );
    }
}
