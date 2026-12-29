#!/bin/sh
# Stands in for speech.cpp. Logs the file of each diarization to "$0.calls".
case "$1" in
  devices)
    echo '{"devices":[{"name":"Vulkan0","description":"Test","kind":"gpu"}]}' ;;
  asr)
    case " $* " in
      *" --diarize "*)
        case " $* " in
          *" combined.wav "*)
            echo '{"file":"combined.wav","stop":"complete","text":"A B","tokens":[
              {"start":1,"end":2,"text":"A"},{"start":3,"end":4,"text":" B"}],
              "regions":[{"speakers":[{"start":1,"end":2,"speaker":3}]},
                         {"speakers":[{"start":3,"end":4,"speaker":0}]}]}'
            exit 0 ;;
          *) exit 1 ;;
        esac ;;
    esac
    for file do
      case "$file" in
        limit.wav)
          case " $* " in
            *" --max-speech-duration-s 35 --speech-pad-ms 600 "*)
              echo '{"file":"limit.wav","stop":"limit","text":"Partial"}'
              exit 3 ;;
            *" --max-speech-duration-s 25 "*)
              echo '{"file":"limit.wav","stop":"complete","text":"Recovered"}' ;;
          esac ;;
        mic.wav) echo '{"file":"mic.wav","stop":"complete","text":"A B C D","tokens":[
          {"start":1,"end":2,"text":"A"},{"start":3,"end":4,"text":" B"},
          {"start":5,"end":6,"text":" C"},{"start":7,"end":8,"text":" D"}]}' ;;
        system.wav) echo '{"file":"system.wav","stop":"complete","text":"E F","tokens":[
          {"start":0,"end":1,"text":"E"},{"start":7,"end":8,"text":" F"}]}' ;;
        silent.wav) echo '{"file":"silent.wav","stop":"complete","text":" "}' ;;
        untimed.wav) echo '{"file":"untimed.wav","stop":"complete","text":"Hello"}' ;;
      esac
    done ;;
  diarize)
    echo "$5" >> "$0.calls"
    echo '{"segments":[{"start":0,"end":2,"speaker":0},{"start":5,"end":6,"speaker":7},
                       {"start":7,"end":8,"speaker":0}]}' ;;
esac
