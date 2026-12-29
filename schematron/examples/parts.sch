<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
  <key name="parts" match="part" use="@code"/>
  <pattern>
    <rule context="/order">
      <assert test="part">Declare a part.</assert>
      <assert test="line">Order a part.</assert>
    </rule>
    <rule context="part">
      <assert test="matches(@code, '^SKU-[0-9]{4}$')">Use SKU- and four digits.</assert>
    </rule>
    <rule context="line">
      <assert test="key('parts', @ref)">Refer to a declared part.</assert>
    </rule>
  </pattern>
</schema>
