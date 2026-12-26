# The launcher sets service_query to a quoted literal. Keep process arguments on the host.
export LC_ALL=C
case "$service_query" in
    /*) ;;
    *) service_query=$(printf '%s' "$service_query" | tr '[:upper:]' '[:lower:]') ;;
esac
service_rows=$(ps -eo pid=,etimes=,lstart=,comm=) || exit $?
printf '%s\n' "$service_rows" | while read -r service_pid service_age weekday month day clock year service_comm; do
    case "$service_pid:$service_age" in :*|*:|*[!0-9:]*) continue ;; esac
    service_cwd=$(readlink "/proc/$service_pid/cwd" 2>/dev/null || :)
    service_jar=''
    case "$service_comm" in
        java|java[0-9]*|javaw)
            service_jar=$(tr '\000' '\n' 2>/dev/null < "/proc/$service_pid/cmdline" |
                awk '/^-jar$/ { want = 1; next } want { if (/\.jar$/ && !/^-/) print; exit }')
            case "$service_jar" in
                /*|'') ;;
                *) if [ -n "$service_cwd" ]; then service_jar="$service_cwd/${service_jar#./}"; fi ;;
            esac
            ;;
    esac

    service_match=''
    case "$service_query" in
        /*)
            case "$service_jar" in "$service_query"|"$service_query/"*) service_match=jar ;; esac
            if [ -z "$service_match" ]; then
                case "$service_cwd/" in "$service_query/"*) service_match=directory ;; esac
            fi
            ;;
        *)
            case "$(printf '%s' "$service_jar" | tr '[:upper:]' '[:lower:]')" in *"$service_query"*) service_match=jar ;; esac
            if [ -z "$service_match" ]; then
                case "$(printf '%s' "$service_comm" | tr '[:upper:]' '[:lower:]')" in *"$service_query"*) service_match=process_name ;; esac
            fi
            if [ -z "$service_match" ]; then
                case "$(printf '%s' "$service_cwd" | tr '[:upper:]' '[:lower:]')" in *"$service_query"*) service_match=directory ;; esac
            fi
            ;;
    esac
    [ -n "$service_match" ] || continue
    # Recheck the PID after reading /proc so a process restart does not mix two observations.
    service_started="$weekday $month $day $clock $year"
    current_started=$(ps -p "$service_pid" -o lstart= 2>/dev/null | awk 'NF { $1=$1; print }')
    [ "$current_started" = "$service_started" ] || continue
    service_identity=$(printf '%s\n%s\n%s\n' "$service_comm" "$service_cwd" "$service_jar" | tr '\t\r' '  ' | paste -sd '\t' -)
    printf '%s\t%s\t%s\t%s\t%s\n' "$service_pid" "$service_age" "$service_started" "$service_match" "$service_identity"
done
