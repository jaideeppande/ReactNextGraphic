# Gathers fonts and the images an app references into one directory.
#   cmake -DLIST=assets.txt -DFONTS=dir -DOUT=dir -P Assets.cmake
file(REMOVE_RECURSE "${OUT}")
file(GLOB fonts "${FONTS}/*.otf")
file(COPY ${fonts} DESTINATION "${OUT}/fonts")
file(STRINGS "${LIST}" lines)
foreach(line IN LISTS lines)
  string(REPLACE "\t" ";" pair "${line}")
  list(GET pair 0 name)
  list(GET pair 1 source)
  file(MAKE_DIRECTORY "${OUT}/images")
  configure_file("${source}" "${OUT}/${name}" COPYONLY)
endforeach()
