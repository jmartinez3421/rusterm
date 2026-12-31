# Integración de Rusterm con zsh. La escribe la app: no la edites.
#
# Rusterm arranca zsh con ZDOTDIR apuntando aquí. Lo primero es devolverlo a su valor, para que
# zsh siga leyendo los archivos del usuario como siempre.
if (( ${+RUSTERM_ZDOTDIR} )); then
  export ZDOTDIR=$RUSTERM_ZDOTDIR
  unset RUSTERM_ZDOTDIR
else
  unset ZDOTDIR
fi
typeset -g _rusterm_key=$RUSTERM_KEY
unset RUSTERM_KEY

[[ -r ${ZDOTDIR:-$HOME}/.zshenv ]] && source ${ZDOTDIR:-$HOME}/.zshenv

if [[ -o interactive && -n $_rusterm_key ]]; then
  typeset -g _rusterm_gap=$'\n'
  # Se instala en el primer prompt, después de .zshrc: así convive con temas y plugins.
  _rusterm_install() {
    precmd_functions=(${precmd_functions:#_rusterm_install})
    autoload -Uz add-zsh-hook add-zle-hook-widget
    add-zsh-hook precmd _rusterm_precmd
    add-zsh-hook preexec _rusterm_preexec
    add-zle-hook-widget line-init _rusterm_line_init
    add-zle-hook-widget line-pre-redraw _rusterm_line
    # Sin el saludo de `login`, lo primero en pantalla es el prompt: no hay de qué separarlo.
    [[ -e ~/.hushlogin ]] || builtin print > $TTY
    builtin print -rn -- $'\e]133;A\a' > $TTY
    _rusterm_prompt
  }
  _rusterm_precmd() {
    # Una fila en blanco antes de la línea que separa las órdenes. Tras `clear` sobra.
    builtin print -rn -- $'\e]133;D;'$?$'\a'"$_rusterm_gap"$'\e]133;A\a' > $TTY
    typeset -g _rusterm_gap=$'\n'
    _rusterm_prompt
  }
  # Las marcas van también en el prompt: zsh lo vuelve a pintar con Ctrl+L o al cambiar el tamaño,
  # y eso borra las que hubiera en la pantalla. Se repasa cada vez por si un tema lo ha rehecho.
  _rusterm_prompt() {
    local start=$'%{\e]133;A\a%}' end=$'%{\e]133;B\a%}' gap=$'\n'
    # Baja y vuelve a subir sin cambiar de columna: así siempre queda una fila libre debajo.
    local below=$'%{\eD\eM%}'
    # Otra fila en blanco después de la línea, si el prompt no empieza ya por una.
    [[ $PS1 == $'\n'* ]] && gap=
    [[ -o prompt_percent && $PS1 != *"$start"* ]] && PS1=$start$gap$PS1$below$end
    return 0
  }
  _rusterm_preexec() {
    [[ $1 == (clear|reset) ]] && _rusterm_gap=
    # Una fila en blanco bajo lo escrito, como la que lleva encima.
    builtin print -rn -- $'\n\e]133;C\a' > $TTY
  }
  _rusterm_line_init() {
    typeset -g _rusterm_last=
    _rusterm_line
  }
  # Informa de la línea que se está editando, solo cuando cambia. La clave impide que la salida de
  # un programa se haga pasar por ella.
  _rusterm_line() {
    emulate -L zsh
    local text=$BUFFER
    local -i end=$(( CURSOR == $#BUFFER ))
    if [[ -n $PREBUFFER || $text == *[[:cntrl:]]* ]] || (( $#text > 1000 )); then
      text= end=0
    fi
    [[ "$end;$text" == "$_rusterm_last" ]] && return
    typeset -g _rusterm_last="$end;$text"
    builtin print -rn -- $'\e]6973;'"$_rusterm_key;$end;$text"$'\a' > $TTY
  }
  precmd_functions+=(_rusterm_install)
fi
