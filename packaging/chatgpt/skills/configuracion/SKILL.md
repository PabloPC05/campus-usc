---
name: configuracion
description: Guía al estudiante para instalar el paquete Campus USC en ChatGPT Desktop (macOS, Windows o el Linux en preview), comprobar que el motor local responde y abrir la sesión del Campus por el flujo oficial. Úsala al instalar el plugin, al configurarlo por primera vez o cuando el motor local no responda.
---

# Configuración de Campus USC en ChatGPT Desktop

Acompaña al estudiante paso a paso, con los nombres exactos de lo que va a ver. No ejecutes
comandos por él ni le pidas credenciales.

## 1. Comprobar el estado

Llama a `campus_plugin_estado` y lee `motor.disponible`:

- `true` → salta al paso 4.
- `false` → el `motivo` dice qué pasa. Sigue con el paso 2.

## 2. El motor local

Este paquete **no trae** el motor: sin él no hay datos del Campus. El motor se instala con el
instalador del proyecto (`campus-usc`), que es la misma pieza verificada del repositorio. Si no
está, dilo sin rodeos y no prometas que el plugin «ya funciona».

Comprobación en una terminal, solo si el estudiante quiere comprobarlo:

```
campus status
```

## 3. El paquete en la app

Los pasos completos, con los nombres de los botones tal como aparecen, están en las instrucciones
del paquete: llama a `campus_plugin_instrucciones` y ve señalando una línea cada vez. Resumen:

1. El paquete vive en una carpeta y la app lo descubre por un catálogo de plugins (marketplace).
2. Hay que reiniciar ChatGPT Desktop para que lo lea.
3. En la pestaña **Plugins**, la fuente del catálogo muestra **Campus USC**; se instala con el
   botón **+**.
4. En un chat nuevo, se escribe `@` y se elige el plugin.

## 4. Acceso al Campus

El acceso es el flujo oficial interactivo, en el navegador:

```
campus login
```

Lo que hay que dejar claro:

- la contraseña y el MFA se escriben **en esa ventana**, nunca en el chat;
- el paquete no lee cookies ni llaveros del navegador;
- la sesión queda guardada por el motor, así que el paso se hace una vez y se repite cuando
  caduque.

## 5. Probar que funciona

En un chat nuevo con el plugin activo: «¿qué tengo esta semana en el Campus?». Debe llamar a una
herramienta de lectura del motor y devolver datos reales. Si responde sin llamar a ninguna
herramienta, el motor no está disponible: vuelve al paso 1.

## Lo que no se debe decir

- Que funciona en ChatGPT web o en hilos en la nube: ejecuta un programa local, así que no.
- Que el Linux está soportado igual que macOS y Windows: la app está **en preview** y su página
  lista las distribuciones (Ubuntu 24.04/26.04 LTS, Debian 13, Fedora 43/44, Arch). Que los
  plugins funcionen ahí no está documentado en ninguna página que hayamos leído: si el estudiante
  está en Linux, dilo como *sin comprobar*, no como avería suya.
- Que está publicado en el directorio público de plugins: la publicación de servidores MCP
  locales está limitada a partners aprobados de OpenAI, y este paquete no lo está.
- Que se instala con doble clic: no hay instalador gráfico; son los pasos del catálogo.
